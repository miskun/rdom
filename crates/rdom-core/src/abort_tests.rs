//! `AbortController` and `AbortSignal` (DOM §3).

use super::*;
use std::pin::{Pin, pin};
use std::task::{Context, Poll};

#[test]
fn new_controller_not_aborted() {
    let c = AbortController::new();
    assert!(!c.is_aborted());
    assert!(!c.signal().is_aborted());
}

#[test]
fn abort_flips_controller_and_signals() {
    let c = AbortController::new();
    let s1 = c.signal();
    let s2 = c.signal();
    c.abort();
    assert!(c.is_aborted());
    assert!(s1.is_aborted());
    assert!(s2.is_aborted());
}

#[test]
fn signal_clone_shares_state() {
    let c = AbortController::new();
    let s = c.signal();
    let s_clone = s.clone();
    c.abort();
    assert!(s.is_aborted());
    assert!(s_clone.is_aborted());
}

#[test]
fn controller_clone_shares_state() {
    let c1 = AbortController::new();
    let c2 = c1.clone();
    let sig = c1.signal();
    c2.abort();
    // Aborting either clone fires the shared signal.
    assert!(c1.is_aborted());
    assert!(c2.is_aborted());
    assert!(sig.is_aborted());
}

#[test]
fn default_constructs_unaborted() {
    let c: AbortController = Default::default();
    assert!(!c.is_aborted());
}

#[test]
fn abort_is_idempotent() {
    let c = AbortController::new();
    c.abort();
    c.abort();
    c.abort();
    assert!(c.is_aborted());
}

// ── Reasons (DOM §3.1, `signal.reason`) ─────────────────────────────

#[test]
fn the_reason_is_the_first_abort_s() {
    let c = AbortController::new();
    let s = c.signal();
    assert_eq!(s.reason(), None);
    c.abort_with(AbortError::TimedOut);
    c.abort();
    assert_eq!(s.reason(), Some(AbortError::TimedOut));
    let plain = AbortController::new();
    plain.abort();
    assert_eq!(plain.signal().reason(), Some(AbortError::Aborted));
}

#[test]
fn an_abort_error_is_an_error_with_words() {
    let e: Box<dyn std::error::Error> = Box::new(AbortError::TimedOut);
    assert_eq!(e.to_string(), "the operation timed out");
    assert_eq!(AbortError::Aborted.to_string(), "the operation was aborted");
}

// ── Abort steps ─────────────────────────────────────────────────────

type Log = Rc<RefCell<Vec<&'static str>>>;

fn log(signal: &AbortSignal, log: &Log, what: &'static str) {
    let log = log.clone();
    signal.on_abort(move || log.borrow_mut().push(what));
}

#[test]
fn steps_run_once_in_order_when_it_aborts() {
    let c = AbortController::new();
    let s = c.signal();
    let l = Log::default();
    log(&s, &l, "first");
    log(&s, &l, "second");
    assert!(l.borrow().is_empty());
    c.abort();
    c.abort();
    assert_eq!(*l.borrow(), ["first", "second"]);
}

/// DOM §3.1, "add an algorithm": nothing is added to an aborted signal.
#[test]
fn steps_added_after_the_abort_never_run() {
    let c = AbortController::new();
    c.abort();
    let l = Log::default();
    log(&c.signal(), &l, "late");
    c.abort();
    assert!(l.borrow().is_empty());
}

/// A step may abort again, add steps and read the reason.
#[test]
fn a_step_may_use_its_own_signal() {
    let c = AbortController::new();
    let s = c.signal();
    let l = Log::default();
    let (c2, s2, l2) = (c.clone(), s.clone(), l.clone());
    s.on_abort(move || {
        assert_eq!(s2.reason(), Some(AbortError::Aborted));
        c2.abort_with(AbortError::TimedOut);
        log(&s2, &l2, "inner");
        l2.borrow_mut().push("outer");
    });
    log(&s, &l, "next");
    c.abort();
    assert_eq!(*l.borrow(), ["outer", "next"]);
    assert_eq!(s.reason(), Some(AbortError::Aborted));
}

// ── `any` (DOM §3.1, "create a dependent abort signal") ─────────────

#[test]
fn any_aborts_with_the_first_of_its_sources() {
    let (a, b) = (AbortController::new(), AbortController::new());
    let any = AbortSignal::any([a.signal(), b.signal()]);
    assert!(!any.is_aborted());
    b.abort_with(AbortError::TimedOut);
    a.abort();
    assert_eq!(any.reason(), Some(AbortError::TimedOut));
    assert!(!AbortSignal::any([]).is_aborted());
}

#[test]
fn any_of_an_aborted_signal_is_aborted_from_the_start() {
    let (a, b) = (AbortController::new(), AbortController::new());
    b.abort_with(AbortError::TimedOut);
    a.abort();
    let any = AbortSignal::any([a.signal(), b.signal()]);
    assert_eq!(any.reason(), Some(AbortError::Aborted), "the first listed");
}

/// The spec marks every dependent before any step runs, and runs the
/// source's steps before the dependents'.
#[test]
fn a_dependent_is_aborted_before_the_source_s_steps_run() {
    let c = AbortController::new();
    let any = AbortSignal::any([c.signal()]);
    let l = Log::default();
    log(&any, &l, "dependent");
    let (l2, seen) = (l.clone(), any.clone());
    c.signal().on_abort(move || {
        assert!(seen.is_aborted());
        l2.borrow_mut().push("source");
    });
    c.abort();
    assert_eq!(*l.borrow(), ["source", "dependent"]);
}

#[test]
fn any_of_any_follows_the_signals_at_the_end() {
    let (a, b) = (AbortController::new(), AbortController::new());
    let outer = AbortSignal::any([AbortSignal::any([a.signal()]), b.signal()]);
    a.abort();
    assert!(outer.is_aborted());
}

/// With steps it must stay although nobody holds it (DOM §3.1.1, garbage
/// collection); without, a signal that lives long must not collect them.
#[test]
fn a_dependent_lives_while_it_has_steps_and_only_then() {
    let c = AbortController::new();
    let l = Log::default();
    log(&AbortSignal::any([c.signal()]), &l, "kept");
    for _ in 0..1000 {
        AbortSignal::any([c.signal()]);
    }
    assert!(
        c.state.dependents.borrow().len() <= 2,
        "dead ones are let go"
    );
    c.abort();
    assert_eq!(*l.borrow(), ["kept"]);
    assert!(c.state.kept.borrow().is_empty());
}

// ── `until_aborted` ─────────────────────────────────────────────────

/// Counts its wakes.
#[derive(Default)]
struct Count(std::sync::atomic::AtomicU32);

impl std::task::Wake for Count {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Count {
    fn get(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

fn poll<F: Future>(f: Pin<&mut F>, count: &std::sync::Arc<Count>) -> Poll<F::Output> {
    let waker = std::sync::Arc::clone(count).into();
    f.poll(&mut Context::from_waker(&waker))
}

/// Says when it is dropped.
struct SaysDrop(Rc<Cell<bool>>);

impl Drop for SaysDrop {
    fn drop(&mut self) {
        self.0.set(true);
    }
}

#[test]
fn until_aborted_gives_the_answer() {
    let c = AbortController::new();
    let count = Default::default();
    let mut f = pin!(c.signal().until_aborted(async { 7 }));
    assert_eq!(poll(f.as_mut(), &count), Poll::Ready(Ok(7)));
}

#[test]
fn an_abort_wakes_the_wait_and_drops_what_it_waited_for() {
    let c = AbortController::new();
    let gone = Rc::new(Cell::new(false));
    let held = SaysDrop(gone.clone());
    let count = Default::default();
    let mut f = pin!(c.signal().until_aborted(async move {
        let _held = held;
        std::future::pending::<()>().await;
    }));
    assert!(poll(f.as_mut(), &count).is_pending());
    assert!(poll(f.as_mut(), &count).is_pending());
    c.abort_with(AbortError::TimedOut);
    assert_eq!(count.get(), 1, "one wait, one wake");
    assert_eq!(
        poll(f.as_mut(), &count),
        Poll::Ready(Err(AbortError::TimedOut))
    );
    assert!(gone.get());
}

#[test]
fn nothing_starts_under_an_aborted_signal() {
    let c = AbortController::new();
    c.abort();
    let count = Default::default();
    let mut f = pin!(c.signal().until_aborted(async { panic!("started") }));
    let answer: Poll<Result<(), _>> = poll(f.as_mut(), &count);
    assert_eq!(answer, Poll::Ready(Err(AbortError::Aborted)));
}

/// A wait that ended leaves nothing behind on a signal that lives on.
#[test]
fn a_wait_that_is_over_is_forgotten() {
    let c = AbortController::new();
    let count = Default::default();
    {
        let mut f = pin!(c.signal().until_aborted(std::future::pending::<()>()));
        assert!(poll(f.as_mut(), &count).is_pending());
        assert_eq!(c.state.waits.borrow().len(), 1);
    }
    assert!(c.state.waits.borrow().is_empty());
    c.abort();
    assert_eq!(count.get(), 0);
}

/// The wait goes on in the task that polled it last.
#[test]
fn the_last_waker_is_the_one_woken() {
    let c = AbortController::new();
    let (first, last) = (Default::default(), Default::default());
    let mut f = pin!(c.signal().until_aborted(std::future::pending::<()>()));
    assert!(poll(f.as_mut(), &first).is_pending());
    assert!(poll(f.as_mut(), &last).is_pending());
    c.abort();
    assert_eq!((first.get(), last.get()), (0, 1));
}

/// The wait alone keeps the dependent signal it is on.
#[test]
fn a_wait_on_any_ends_with_its_source() {
    let c = AbortController::new();
    let count = Default::default();
    let mut f = pin!(AbortSignal::any([c.signal()]).until_aborted(std::future::pending::<()>()));
    assert!(poll(f.as_mut(), &count).is_pending());
    c.abort();
    assert_eq!(
        poll(f.as_mut(), &count),
        Poll::Ready(Err(AbortError::Aborted))
    );
}

/// A signal of the whole app beside one of each request: what a request's
/// abort ended is not kept until the app ends.
#[test]
fn an_aborted_dependent_leaves_nothing_on_its_other_sources() {
    let (app, request) = (AbortController::new(), AbortController::new());
    let ran = Log::default();
    {
        let either = AbortSignal::any([app.signal(), request.signal()]);
        log(&either, &ran, "ended");
    }
    assert_eq!(app.state.kept.borrow().len(), 1);
    request.abort();
    assert!(app.state.kept.borrow().is_empty());
    assert!(app.state.dependents.borrow().is_empty());
    app.abort();
    assert_eq!(*ran.borrow(), ["ended"]);
}
