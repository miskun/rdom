//! `spawn`, `DomHandle` and what wakes a task (`specs/ASYNC.md` §Rules and
//! §Invariants: each attack listed there is a test here or in
//! `app/live_tests.rs`).

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use rdom_core::{AbortController, AbortError, AbortSignal, ListenerOptions, NodeId};

use super::DomHandleError;
use crate::render::{Terminal, TestBackend};
use crate::runtime::app::{App, AppHandle};
use crate::runtime::timers::{TimerCtx, TuiTimers};
use crate::{DomHandle, Stylesheet, TuiAccessorsMut, TuiDom, TuiEventCtx};

type Log = Rc<RefCell<Vec<String>>>;

const LONG: Duration = Duration::from_secs(20);

/// A button in a page; `click` runs at each click.
fn page(click: impl FnMut(&mut TuiEventCtx<'_>) + 'static) -> (App<TestBackend>, NodeId) {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let button = dom.create_element("button");
    dom.append_child(root, button).unwrap();
    dom.add_event_listener(button, "click", ListenerOptions::default(), click)
        .unwrap();
    let terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)
        .unwrap()
        .with_virtual_clock();
    app.advance(0).unwrap();
    (app, button)
}

/// Click it, and finish the round.
fn click(app: &mut App<TestBackend>, button: NodeId) {
    press(app, button);
    app.advance(0).unwrap();
}

/// Click it as an event of the terminal would: through `handle_event`.
fn press(app: &mut App<TestBackend>, button: NodeId) {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    app.dom_mut().node_mut(button).focus();
    app.handle_event(Event::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
}

/// A page whose click spawns what `task` makes.
fn spawning<F>(task: impl Fn() -> F + 'static) -> (App<TestBackend>, NodeId)
where
    F: AsyncFnOnce(DomHandle) + 'static,
{
    page(move |ctx| ctx.spawn(task()))
}

fn say(log: &Log, what: impl Into<String>) {
    log.borrow_mut().push(what.into());
}

/// Something to wait for, and its other end: what `open` lets through.
#[derive(Clone, Default)]
struct Gate(Arc<Mutex<(bool, Vec<Waker>)>>);

impl Gate {
    fn open(&self) {
        let mut inner = self.0.lock().unwrap();
        inner.0 = true;
        let wakers = std::mem::take(&mut inner.1);
        drop(inner);
        wakers.into_iter().for_each(Waker::wake);
    }

    async fn wait(&self) {
        std::future::poll_fn(|cx| {
            let mut inner = self.0.lock().unwrap();
            if inner.0 {
                return Poll::Ready(());
            }
            inner.1.push(cx.waker().clone());
            Poll::Pending
        })
        .await
    }

    /// The waker of the task that waits.
    fn waker(&self) -> Waker {
        self.0.lock().unwrap().1.last().unwrap().clone()
    }
}

// ── Turns ───────────────────────────────────────────────────────────

/// Rule 1: after the listeners of the event, at its microtask checkpoint,
/// in the order things were queued.
#[test]
fn a_task_starts_after_the_event_s_listeners() {
    let log = Log::default();
    let l = log.clone();
    let (mut app, button) = page(move |ctx| {
        let (a, b, c) = (l.clone(), l.clone(), l.clone());
        ctx.queue_microtask(move |_| say(&a, "microtask"));
        ctx.spawn(async move |_| say(&b, "task"));
        ctx.queue_microtask(move |_| say(&c, "later microtask"));
        say(&l, "listener");
    });
    let l = log.clone();
    app.dom_mut()
        .add_event_listener(button, "click", ListenerOptions::default(), move |_| {
            say(&l, "second listener");
        })
        .unwrap();
    press(&mut app, button);
    let expected = [
        "listener",
        "second listener",
        "microtask",
        "task",
        "later microtask",
    ];
    assert_eq!(*log.borrow(), expected);
    assert_eq!(app.pending_tasks(), 0);
}

#[test]
fn a_task_changes_the_dom_before_and_after_a_wait() {
    let gate = Gate::default();
    let g = gate.clone();
    let node = Rc::new(Cell::new(None));
    let n = node.clone();
    let (mut app, button) = spawning(move || {
        let (gate, n) = (g.clone(), n.get().unwrap());
        async move |page: DomHandle| {
            page.with(|ctx| ctx.dom.set_attribute(n, "class", "busy").unwrap());
            gate.wait().await;
            page.with(|ctx| ctx.dom.set_attribute(n, "class", "done").unwrap());
        }
    });
    node.set(Some(button));
    click(&mut app, button);
    assert!(app.dom().has_class(button, "busy"));
    assert_eq!(app.pending_tasks(), 1);
    gate.open();
    app.advance(0).unwrap();
    assert!(app.dom().has_class(button, "done"));
    assert_eq!(app.pending_tasks(), 0);
}

/// Rule 2: a callback's wake is a microtask of the same checkpoint.
#[test]
fn a_wake_from_a_timer_is_answered_before_the_next_timer() {
    let log = Log::default();
    let l = log.clone();
    let (mut app, button) = page(move |ctx| {
        let gate = Gate::default();
        let (g, task) = (gate.clone(), l.clone());
        ctx.spawn(async move |_| {
            g.wait().await;
            say(&task, "task");
        });
        let first = l.clone();
        ctx.set_timeout(
            move |_| {
                gate.open();
                say(&first, "first timer");
            },
            5,
        );
        let second = l.clone();
        ctx.set_timeout(move |_| say(&second, "second timer"), 5);
    });
    click(&mut app, button);
    app.advance(5).unwrap();
    assert_eq!(*log.borrow(), ["first timer", "task", "second timer"]);
}

/// One that yields again and again gets one turn a round, so the app goes on.
#[test]
fn a_task_that_wakes_itself_waits_for_the_next_round() {
    let turns = Rc::new(Cell::new(0));
    let t = turns.clone();
    let (mut app, button) = spawning(move || {
        let turns = t.clone();
        async move |_| {
            std::future::poll_fn(|cx| {
                turns.set(turns.get() + 1);
                cx.waker().wake_by_ref();
                Poll::<()>::Pending
            })
            .await
        }
    });
    press(&mut app, button);
    assert_eq!(turns.get(), 1);
    app.advance(0).unwrap();
    app.advance(0).unwrap();
    assert_eq!(turns.get(), 3);
}

#[test]
fn a_task_may_spawn_another() {
    let log = Log::default();
    let l = log.clone();
    let (mut app, button) = spawning(move || {
        let l = l.clone();
        async move |page: DomHandle| {
            let inner = l.clone();
            page.with(|ctx| ctx.spawn(async move |_| say(&inner, "inner")));
            say(&l, "outer");
        }
    });
    press(&mut app, button);
    assert_eq!(*log.borrow(), ["outer", "inner"]);
}

// ── Wakes ───────────────────────────────────────────────────────────

/// Every wake of a round is one turn, also from many threads, and one that
/// comes during the turn is not lost.
#[test]
fn many_wakes_are_one_turn_and_none_is_lost() {
    let gate = Gate::default();
    let turns = Rc::new(Cell::new(0));
    let (g, t) = (gate.clone(), turns.clone());
    let (mut app, button) = spawning(move || {
        let (g, turns) = (g.clone(), t.clone());
        async move |_| {
            std::future::poll_fn(|cx| {
                turns.set(turns.get() + 1);
                let mut inner = g.0.lock().unwrap();
                inner.1.push(cx.waker().clone());
                if inner.0 {
                    return Poll::Ready(());
                }
                Poll::Pending
            })
            .await
        }
    });
    click(&mut app, button);
    assert_eq!(turns.get(), 1);
    let waker = gate.waker();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| (0..250).for_each(|_| waker.wake_by_ref()));
        }
    });
    app.advance(0).unwrap();
    assert_eq!(turns.get(), 2);
    // Opened between that turn and the next wake: the wake sees it.
    gate.open();
    app.advance(0).unwrap();
    assert_eq!((turns.get(), app.pending_tasks()), (3, 0));
}

#[test]
fn a_wake_after_the_task_or_the_app_ended_does_nothing() {
    let gate = Gate::default();
    let (mut app, button) = spawning({
        let gate = gate.clone();
        move || {
            let gate = gate.clone();
            async move |_| gate.wait().await
        }
    });
    click(&mut app, button);
    let waker = gate.waker();
    gate.open();
    app.advance(0).unwrap();
    assert_eq!(app.pending_tasks(), 0);
    waker.wake_by_ref();
    app.advance(0).unwrap();
    drop(app);
    waker.wake_by_ref();
    std::thread::spawn(move || waker.wake()).join().unwrap();
}

/// Threads wake a task again and again while it runs: it ends all the same,
/// having seen every message.
#[test]
fn wakes_that_race_with_turns_lose_nothing() {
    const EACH: usize = 2000;
    let (send, receive) = tokio::sync::mpsc::unbounded_channel::<usize>();
    let sum = Rc::new(Cell::new(0));
    let (s, receive) = (sum.clone(), RefCell::new(Some(receive)));
    let (mut app, button) = spawning(move || {
        let (sum, mut receive) = (s.clone(), receive.take().unwrap());
        async move |_| {
            while let Some(n) = receive.recv().await {
                sum.set(sum.get() + n);
            }
        }
    });
    click(&mut app, button);
    for _ in 0..4 {
        let send = send.clone();
        std::thread::spawn(move || (0..EACH).for_each(|n| send.send(n).unwrap()));
    }
    drop(send);
    assert!(app.wait_until(LONG, |a| a.pending_tasks() == 0).unwrap());
    assert_eq!(sum.get(), 4 * (EACH * (EACH - 1) / 2));
}

/// What a recorder wrote.
#[derive(Clone, Default)]
struct File(Arc<Mutex<Vec<u8>>>);
impl std::io::Write for File {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl File {
    fn marked(&self) -> bool {
        String::from_utf8_lossy(&self.0.lock().unwrap()).contains("unreplayable")
    }
}

/// Rule 7: a recording cannot replay a wake by another thread, and can one by
/// a callback.
#[test]
fn only_a_wake_by_another_thread_marks_a_recording() {
    let file = File::default();
    let gates = [Gate::default(), Gate::default()];
    let g = gates.clone();
    let (app, button) = spawning(move || {
        let g = g.clone();
        async move |_| {
            g[0].wait().await;
            g[1].wait().await;
        }
    });
    let recorder = crate::runtime::record::Recorder::new(file.clone());
    let mut app = app.with_recorder(recorder);
    click(&mut app, button);
    gates[0].open();
    app.advance(0).unwrap();
    assert!(!file.marked());
    let last = gates[1].clone();
    std::thread::spawn(move || last.open()).join().unwrap();
    app.advance(0).unwrap();
    assert_eq!(app.pending_tasks(), 0);
    assert!(file.marked());
}

// ── The DOM ─────────────────────────────────────────────────────────

/// What a `with` or `try_with` answered in a place it must not work.
fn refused(page: &DomHandle) -> Option<DomHandleError> {
    page.try_with(|_| ()).err()
}

#[test]
fn a_handle_has_no_dom_outside_a_turn_or_inside_another_with() {
    let kept: Rc<RefCell<Option<DomHandle>>> = Rc::default();
    let k = kept.clone();
    let (mut app, button) = spawning(move || {
        let kept = k.clone();
        async move |page: DomHandle| {
            assert_eq!(refused(&page), None);
            let inner = page.with(|_| refused(&page));
            assert_eq!(inner, Some(DomHandleError::InUse));
            // The outer one ended: it is to be had again.
            assert_eq!(refused(&page), None);
            *kept.borrow_mut() = Some(page);
        }
    });
    click(&mut app, button);
    let page = kept.take().unwrap();
    assert_eq!(refused(&page), Some(DomHandleError::OutsideTask));
    let p = AssertUnwindSafe(&page);
    let panic = catch_unwind(move || p.with(|_| ())).unwrap_err();
    let said = panic.downcast_ref::<String>().unwrap();
    assert!(
        said.starts_with("DomHandle::with: used outside a running task"),
        "{said}"
    );
    drop(app);
    assert_eq!(refused(&page), Some(DomHandleError::OutsideTask));
}

/// A listener that a `with` dispatched to has the DOM in its own context.
#[test]
fn a_listener_within_a_with_is_told_to_use_its_context() {
    let seen = Rc::new(Cell::new(None));
    let kept: Rc<RefCell<Option<DomHandle>>> = Rc::default();
    let (k, node) = (kept.clone(), Rc::new(Cell::new(None)));
    let n = node.clone();
    let (mut app, button) = spawning(move || {
        let (kept, n) = (k.clone(), n.get().unwrap());
        async move |page: DomHandle| {
            *kept.borrow_mut() = Some(page.clone());
            page.with(|ctx| ctx.dom.node_mut(n).blur());
        }
    });
    node.set(Some(button));
    let s = seen.clone();
    app.dom_mut()
        .add_event_listener(button, "blur", ListenerOptions::default(), move |_| {
            s.set(refused(kept.borrow().as_ref().unwrap()));
        })
        .unwrap();
    click(&mut app, button);
    assert_eq!(seen.get(), Some(DomHandleError::InUse));
}

#[test]
fn an_element_that_went_away_is_an_error_not_another_element() {
    let gate = Gate::default();
    let answer = Rc::new(Cell::new(None));
    let node = Rc::new(Cell::new(None));
    let (g, a, n) = (gate.clone(), answer.clone(), node.clone());
    let (mut app, button) = spawning(move || {
        let (g, a, n) = (g.clone(), a.clone(), n.get().unwrap());
        async move |page: DomHandle| {
            g.wait().await;
            a.set(Some(
                page.with(|ctx| ctx.dom.set_attribute(n, "id", "x").is_err()),
            ));
        }
    });
    let dom = app.dom_mut();
    let (root, list) = (dom.root(), dom.create_element("ul"));
    dom.append_child(root, list).unwrap();
    node.set(Some(list));
    click(&mut app, button);
    let dom = app.dom_mut();
    dom.remove_child_dropping(root, list).unwrap();
    let other = dom.create_element("ol");
    dom.append_child(root, other).unwrap();
    gate.open();
    app.advance(0).unwrap();
    assert_eq!(answer.get(), Some(true));
    assert_eq!(app.dom().get_attribute(other, "id"), None);
}

/// Invariant 1: the App has its DOM again, whatever the task did.
#[test]
fn a_panic_in_a_task_gives_the_dom_back() {
    let (mut app, button) =
        spawning(|| async move |page: DomHandle| page.with(|_| panic!("in a task")));
    let clicked = catch_unwind(AssertUnwindSafe(|| press(&mut app, button)));
    assert!(clicked.is_err());
    assert!(app.dom().len() > 1);
    assert_eq!(app.pending_tasks(), 0);
    // And the next task works.
    app.advance(0).unwrap();
}

/// Uses the DOM as it is dropped.
struct LastWord(DomHandle, Rc<Cell<Option<bool>>>);

impl Drop for LastWord {
    fn drop(&mut self) {
        self.1.set(Some(self.0.try_with(|_| ()).is_ok()));
    }
}

/// What an ended task held is dropped within its last turn; what one that is
/// left holds, without the DOM.
#[test]
fn a_drop_has_the_dom_in_a_turn_and_not_when_leaving() {
    let ended = Rc::new(Cell::new(None));
    let left = Rc::new(Cell::new(None));
    let (e, l) = (ended.clone(), left.clone());
    let (mut app, button) = page(move |ctx| {
        let (e, l) = (e.clone(), l.clone());
        ctx.spawn(async move |page| drop(LastWord(page, e)));
        ctx.spawn(async move |page| {
            let _word = LastWord(page, l);
            std::future::pending::<()>().await;
        });
    });
    click(&mut app, button);
    assert_eq!((ended.get(), left.get()), (Some(true), None));
    drop(app);
    assert_eq!(left.get(), Some(false));
}

/// A panic on the way out of a panic would end the process: the DOM is still
/// there for what the task held.
#[test]
fn a_panicking_task_drops_what_it_held_with_the_dom_at_hand() {
    let last = Rc::new(Cell::new(None));
    let l = last.clone();
    let (mut app, button) = spawning(move || {
        let l = l.clone();
        async move |page: DomHandle| {
            let _word = LastWord(page, l);
            panic!("in a task");
        }
    });
    assert!(catch_unwind(AssertUnwindSafe(|| press(&mut app, button))).is_err());
    assert_eq!(last.get(), Some(true));
}

/// Neither tasks nor the handles they keep keep the App's things alive.
#[test]
fn an_app_that_goes_takes_its_tasks_along() {
    let held = Rc::new(());
    let h = held.clone();
    let (mut app, button) = spawning(move || {
        let h = h.clone();
        async move |page: DomHandle| {
            let _held = (h, page);
            std::future::pending::<()>().await;
        }
    });
    click(&mut app, button);
    assert_eq!(app.pending_tasks(), 1);
    let scheduler = Rc::downgrade(&app.scheduler);
    drop(app);
    assert!(scheduler.upgrade().is_none());
    assert_eq!(Rc::strong_count(&held), 1);
}

/// Two on one thread: a turn of the one leaves the other's tasks alone.
#[test]
fn two_apps_on_one_thread_keep_apart() {
    let (one, two) = (Log::default(), Log::default());
    let make = |log: &Log| {
        let (log, gate) = (log.clone(), Gate::default());
        let g = gate.clone();
        let (mut app, button) = spawning(move || {
            let (log, gate) = (log.clone(), g.clone());
            async move |page: DomHandle| {
                gate.wait().await;
                page.with(|ctx| say(&log, format!("{} nodes", ctx.dom.len())));
            }
        });
        click(&mut app, button);
        (app, gate)
    };
    let ((mut a, gate_a), (mut b, gate_b)) = (make(&one), make(&two));
    gate_a.open();
    b.advance(0).unwrap();
    assert!(one.borrow().is_empty() && two.borrow().is_empty());
    gate_b.open();
    a.advance(0).unwrap();
    assert_eq!((one.borrow().len(), two.borrow().len()), (1, 0));
    b.advance(0).unwrap();
    assert_eq!(two.borrow().len(), 1);
}

#[test]
#[should_panic(expected = "spawn: no App is running on this thread")]
fn spawn_needs_an_app() {
    let mut dom = TuiDom::new();
    let root = dom.root();
    dom.add_event_listener(root, "click", ListenerOptions::default(), |ctx| {
        ctx.spawn(async |_| ());
    })
    .unwrap();
    dom.node_mut(root).click();
}

// ── Signals ─────────────────────────────────────────────────────────

#[test]
fn a_time_limit_is_on_the_app_s_clock() {
    let said = Rc::new(RefCell::new(None));
    let s = said.clone();
    let (mut app, button) = page(move |ctx| {
        let (signal, s) = (ctx.abort_timeout(100), s.clone());
        ctx.spawn(async move |_| {
            let never = signal.until_aborted(std::future::pending::<()>()).await;
            *s.borrow_mut() = never.err();
        });
    });
    click(&mut app, button);
    app.advance(99).unwrap();
    assert_eq!(*said.borrow(), None);
    app.advance(1).unwrap();
    assert_eq!(*said.borrow(), Some(AbortError::TimedOut));
    assert_eq!(app.pending_tasks(), 0);
}

/// `AbortSignal.any([cancel, AbortSignal.timeout(…)])`, and a task that ends
/// its own work.
#[test]
fn a_task_may_abort_itself_and_the_limit_no_longer_counts() {
    let said = Rc::new(RefCell::new(None));
    let s = said.clone();
    let (mut app, button) = page(move |ctx| {
        let cancel = AbortController::new();
        let signal = AbortSignal::any([cancel.signal(), ctx.abort_timeout(100)]);
        let s = s.clone();
        ctx.spawn(async move |_| {
            let work = async {
                cancel.abort();
                std::future::pending::<()>().await;
            };
            *s.borrow_mut() = signal.until_aborted(work).await.err();
        });
    });
    click(&mut app, button);
    assert_eq!(*said.borrow(), Some(AbortError::Aborted));
    app.advance(100).unwrap();
    assert_eq!(*said.borrow(), Some(AbortError::Aborted));
}

/// The pattern of a search box: the newer one ends the one before.
#[test]
fn a_newer_search_ends_the_older() {
    let log = Log::default();
    let (l, current) = (log.clone(), RefCell::new(AbortController::new()));
    let count = Cell::new(0);
    let gates = [Gate::default(), Gate::default()];
    let g = gates.clone();
    let (mut app, button) = page(move |ctx| {
        let controller = AbortController::new();
        current.replace(controller.clone()).abort();
        let signal = controller.signal();
        let n = count.replace(count.get() + 1);
        let (gate, l) = (g[n].clone(), l.clone());
        ctx.spawn(
            async move |_| match signal.until_aborted(gate.wait()).await {
                Ok(()) => say(&l, format!("found {n}")),
                Err(why) => say(&l, format!("{n}: {why}")),
            },
        );
    });
    click(&mut app, button);
    click(&mut app, button);
    assert_eq!(*log.borrow(), ["0: the operation was aborted"]);
    // Its answer comes late, and nobody hears of it.
    gates.iter().for_each(Gate::open);
    app.advance(0).unwrap();
    assert_eq!(log.borrow()[1..], ["found 1"]);
}

// ── Checkpoints, handles and stylesheets ────────────────────────────

/// Rule: a checkpoint after each input event, tick and injected closure.
#[test]
fn microtasks_run_after_each_of_them() {
    let log = Log::default();
    let l = log.clone();
    let (mut app, button) = page(move |ctx| {
        let l = l.clone();
        ctx.queue_microtask(move |_| say(&l, "event"));
    });
    press(&mut app, button);
    assert_eq!(*log.borrow(), ["event"]);

    let sent = Arc::new(Mutex::new(Vec::new()));
    for n in 0..2 {
        let sent = sent.clone();
        app.handle().inject(move |ctx| {
            sent.lock().unwrap().push(format!("closure {n}"));
            ctx.queue_microtask(move |_| sent.lock().unwrap().push(format!("microtask {n}")));
        });
    }
    app.drain_handle_injections();
    let expected = ["closure 0", "microtask 0", "closure 1", "microtask 1"];
    assert_eq!(*sent.lock().unwrap(), expected);

    let l = log.clone();
    let mut app = app.with_tick_handler(move |ctx| {
        let l = l.clone();
        ctx.spawn(async move |_| say(&l, "tick"));
        crate::ControlFlow::Continue
    });
    app.tick();
    assert_eq!(log.borrow()[1..], ["tick"]);
}

#[test]
fn every_context_has_a_handle_to_the_app() {
    let handles: Rc<RefCell<Vec<AppHandle>>> = Rc::default();
    let h = handles.clone();
    let (mut app, button) = page(move |ctx| {
        h.borrow_mut().push(ctx.app_handle());
        let h = h.clone();
        ctx.spawn(async move |page| h.borrow_mut().push(page.with(|ctx| ctx.app_handle())));
    });
    click(&mut app, button);
    assert_eq!(handles.borrow().len(), 2);
    for handle in handles.take() {
        let count = Arc::new(());
        let c = count.clone();
        handle.inject(move |_| drop(c));
        assert_eq!(Arc::strong_count(&count), 2);
        app.advance(0).unwrap();
        assert_eq!(Arc::strong_count(&count), 1);
    }
}

/// A listener changes the document's stylesheets, as a script changes
/// `document.adoptedStyleSheets`; the id it gets is the sheet's.
#[test]
fn a_listener_and_a_task_change_stylesheets() {
    use crate::render::Color;
    use crate::style::TuiStyle;
    use crate::style::cascade::computed_of;
    let sheet = |color| Stylesheet::new().rule_unchecked("button", TuiStyle::new().fg(color));
    let (red, blue) = (Color::Rgb(255, 0, 0), Color::Rgb(0, 0, 255));
    let ids = Rc::new(RefCell::new(Vec::new()));
    let i = ids.clone();
    let (mut app, button) = page(move |ctx| {
        let id = ctx.push_stylesheet(sheet(red));
        i.borrow_mut().push(id);
        let i = i.clone();
        ctx.set_timeout(
            move |ctx: &mut TimerCtx<'_>| {
                ctx.remove_stylesheet(id);
                i.borrow_mut().push(ctx.push_stylesheet(sheet(blue)));
            },
            10,
        );
    });
    let base = app.stylesheet_ids()[0];
    let fg = |app: &App<TestBackend>| computed_of(app.dom(), button).fg;
    press(&mut app, button);
    assert_eq!(app.stylesheet_ids(), [base, ids.borrow()[0]]);
    app.advance(0).unwrap();
    assert_eq!(fg(&app), red);
    app.advance(10).unwrap();
    assert_eq!(app.stylesheet_ids(), [base, ids.borrow()[1]]);
    assert_eq!(fg(&app), blue);
}

/// One asked for by a listener that a frame runs is in that frame or the next
/// round, which comes at once.
#[test]
fn a_sheet_asked_for_during_a_frame_does_not_wait() {
    let (mut app, _) = page(|_| {});
    app.scheduler.borrow_mut().sheets.push(Stylesheet::new());
    assert!(app.scheduler.borrow().has_ready_work());
    app.draw_if_dirty().unwrap();
    assert!(!app.scheduler.borrow().has_ready_work());
    assert_eq!(app.stylesheet_ids().len(), 2);
}

// ── `wait_until` ────────────────────────────────────────────────────

#[test]
fn wait_until_gives_up_at_its_limit() {
    let (mut app, button) = spawning(|| async move |_| std::future::pending::<()>().await);
    click(&mut app, button);
    let start = Instant::now();
    let limit = Duration::from_millis(30);
    assert!(!app.wait_until(limit, |a| a.pending_tasks() == 0).unwrap());
    assert!(start.elapsed() >= limit);
}

/// It sleeps until something comes, and is not late.
#[test]
fn wait_until_sleeps_between_results() {
    let (mut app, button) = page(move |ctx| {
        let app = ctx.app_handle();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            app.quit();
        });
    });
    click(&mut app, button);
    let mut rounds = 0;
    let quit = app.wait_until(LONG, |a| {
        rounds += 1;
        a.quit_requested()
    });
    assert!(quit.unwrap());
    assert!(rounds <= 5, "{rounds} rounds");
}

/// On the wall clock timers go on.
#[test]
fn wait_until_runs_timers_on_the_wall_clock() {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let button = dom.create_element("button");
    dom.append_child(root, button).unwrap();
    dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
        ctx.set_timeout(
            move |ctx| ctx.dom.set_attribute(button, "class", "late").unwrap(),
            20,
        );
    })
    .unwrap();
    let terminal = Terminal::new(TestBackend::new(20, 4)).unwrap();
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal).unwrap();
    press(&mut app, button);
    let late = |app: &App<TestBackend>| app.dom().has_class(button, "late");
    assert!(app.wait_until(LONG, late).unwrap());
}

/// Code of the app may block its thread, and take the thread's wake with it
/// (`thread::park`, `mpsc::Receiver::recv`): what is waited for is not late.
#[test]
fn wait_until_sees_a_call_whose_wake_another_wait_took() {
    let (mut app, _) = page(|_| {});
    let (handle, got) = (app.handle(), Rc::new(Cell::new(false)));
    let arrived = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut asked = false;
    let start = Instant::now();
    let there = app.wait_until(LONG, |_| {
        if !std::mem::replace(&mut asked, true) {
            let (handle, arrived) = (handle.clone(), arrived.clone());
            let other = std::thread::spawn(move || {
                handle.inject(move |_| arrived.store(true, std::sync::atomic::Ordering::Relaxed));
            });
            other.join().unwrap();
            std::thread::park_timeout(Duration::ZERO);
        }
        got.set(arrived.load(std::sync::atomic::Ordering::Relaxed));
        got.get()
    });
    assert!(there.unwrap());
    assert!(start.elapsed() < LONG);
}

/// Work that is always ready puts no tick off.
#[test]
fn wait_until_ticks_beside_a_busy_task() {
    let ticked = Rc::new(Cell::new(false));
    let t = ticked.clone();
    let mut app = App::with_backend(
        TuiDom::new(),
        Stylesheet::new(),
        Terminal::new(TestBackend::new(20, 4)).unwrap(),
    )
    .unwrap()
    .with_tick_handler(move |_| {
        t.set(true);
        crate::runtime::app::ControlFlow::Continue
    });
    app.handle().inject(|ctx| {
        ctx.spawn(async |_| {
            std::future::poll_fn(|cx| {
                cx.waker().wake_by_ref();
                Poll::<()>::Pending
            })
            .await
        })
    });
    assert!(
        app.wait_until(Duration::from_secs(5), |_| ticked.get())
            .unwrap()
    );
}

/// The others that were woken with it have their turn still.
#[test]
fn a_panic_in_a_task_keeps_the_turns_of_the_others() {
    let gate = Gate::default();
    let g = gate.clone();
    let (mut app, button) = page(move |ctx| {
        for first in [true, false] {
            let g = g.clone();
            ctx.spawn(async move |_| {
                g.wait().await;
                assert!(!first, "a bug");
            });
        }
    });
    click(&mut app, button);
    std::thread::spawn(move || gate.open()).join().unwrap();
    assert!(catch_unwind(AssertUnwindSafe(|| app.advance(0))).is_err());
    app.advance(0).unwrap();
    assert_eq!(app.pending_tasks(), 0);
}

/// Also when the task was to go on anyway: what it finds is the thread's.
#[test]
fn a_thread_s_wake_of_a_task_that_is_queued_counts_too() {
    let waker: Arc<Mutex<Option<Waker>>> = Arc::default();
    let w = waker.clone();
    let (app, button) = spawning(move || {
        let w = w.clone();
        async move |_| {
            let mut turns = 0;
            std::future::poll_fn(|cx| {
                turns += 1;
                *w.lock().unwrap() = Some(cx.waker().clone());
                cx.waker().wake_by_ref();
                if turns == 3 {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await
        }
    });
    let file = File::default();
    let recorder = crate::runtime::record::Recorder::new(file.clone());
    let mut app = app.with_recorder(recorder);
    press(&mut app, button);
    assert!(!file.marked());
    let waker = waker.lock().unwrap().take().unwrap();
    std::thread::spawn(move || waker.wake()).join().unwrap();
    app.advance(0).unwrap();
    assert!(file.marked());
}
