//! `AbortController` / `AbortSignal` — listener lifetime management.
//!
//! Modern DOM pattern (introduced in the WHATWG Fetch spec, later
//! adopted by DOM, AbortSignal spec §3). The usage pattern:
//!
//! ```ignore
//! let ctrl = AbortController::new();
//! let sig = ctrl.signal();
//!
//! dom.add_event_listener(btn, "click",
//!     ListenerOptions::default().with_signal(sig.clone()),
//!     |ctx| { /* ... */ })?;
//! dom.add_event_listener(btn, "mouseover",
//!     ListenerOptions::default().with_signal(sig.clone()),
//!     |ctx| { /* ... */ })?;
//!
//! // Later — one call removes BOTH listeners on the next dispatch visit.
//! ctrl.abort();
//! ```
//!
//! Far more ergonomic than tracking individual [`ListenerId`]s.
//! Critical for scope-bound handlers (component un-mount, dialog
//! close, event-loop iteration boundaries).
//!
//! ## Semantics
//!
//! - `AbortController` is the *write* handle: construction + `abort()`.
//!   Hold it in the scope that decides when listeners should die.
//! - `AbortSignal` is the *read-only* handle. Clone it cheaply
//!   (`Rc<..>` under the hood). Pass one copy per listener to
//!   `ListenerOptions::with_signal`.
//! - When `abort()` is called: the shared state flips. Listeners
//!   whose signal is aborted are dropped lazily — the next time the
//!   dispatcher visits them, they're skipped *and* removed from
//!   storage. No reverse-index or eager scan needed.
//! - Adding a listener with an already-aborted signal is a no-op:
//!   `add_event_listener` returns a valid `ListenerId` but the
//!   listener never fires and is dropped on first dispatch visit.
//!   Matches browser behavior.
//! - Safe under re-entrancy: a handler calling `controller.abort()`
//!   flips the flag; the *current* handler keeps running to
//!   completion (synchronous dispatch). *Subsequent* listeners on
//!   the current node and later nodes see the aborted flag and skip.
//!
//! ## More than listeners
//!
//! A signal ends any work it is given to. [`AbortSignal::on_abort`] adds
//! steps to run when it fires (a signal's `abort` event);
//! [`AbortSignal::until_aborted`] waits for a future only until then, as
//! `fetch(url, { signal })` does; [`AbortSignal::any`] fires with the first
//! of several; [`AbortSignal::reason`] says why.
//!
//! ## Single-threaded
//!
//! rdom-core is single-threaded, and so is a signal: it is not `Send`. Work
//! on another thread is told by a step that tells it.
//!
//! [`ListenerId`]: crate::ListenerId

use std::cell::{Cell, RefCell};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};

/// Why a signal aborted (`signal.reason`), and what a wait it ended answers
/// ([`AbortSignal::until_aborted`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AbortError {
    /// Someone called [`AbortController::abort`]: the web's `"AbortError"`.
    Aborted,
    /// Its time was up: the web's `"TimeoutError"`.
    TimedOut,
}

impl std::fmt::Display for AbortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Aborted => "the operation was aborted",
            Self::TimedOut => "the operation timed out",
        })
    }
}

impl std::error::Error for AbortError {}

/// What a controller and its signals share.
#[derive(Default)]
struct AbortState {
    aborted: Cell<bool>,
    reason: RefCell<Option<AbortError>>,
    /// To run when it aborts, in order.
    steps: RefCell<Vec<Box<dyn FnOnce()>>>,
    /// The waits on it ([`UntilAborted`]), by id.
    waits: RefCell<Vec<(u64, Waker)>>,
    next_wait: Cell<u64>,
    /// The signals of [`AbortSignal::any`] that abort with it.
    dependents: RefCell<Vec<Weak<AbortState>>>,
    /// Those with steps, which run although nobody else holds the signal.
    kept: RefCell<Vec<Rc<AbortState>>>,
    /// What it aborts with, on a signal of `any`; none of them depends on
    /// another.
    sources: Vec<Weak<AbortState>>,
}

impl std::fmt::Debug for AbortState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AbortState")
            .field("reason", &self.reason.borrow())
            .finish_non_exhaustive()
    }
}

impl AbortState {
    /// It has aborted: the signals it was made of (`any`) need it no more.
    fn leave_sources(&self) {
        for source in self.sources.iter().filter_map(Weak::upgrade) {
            let kept = &mut source.kept.borrow_mut();
            kept.retain(|k| !std::ptr::eq(Rc::as_ptr(k), self));
            let dependents = &mut source.dependents.borrow_mut();
            dependents.retain(|d| !std::ptr::eq(d.as_ptr(), self));
        }
    }

    /// Mark it aborted; `false` if it was.
    fn mark(&self, reason: &AbortError) -> bool {
        if self.aborted.replace(true) {
            return false;
        }
        *self.reason.borrow_mut() = Some(reason.clone());
        true
    }

    /// Run what waited for the abort. Nothing is borrowed meanwhile: a step
    /// may use the signal.
    fn run(&self) {
        for step in self.steps.take() {
            step();
        }
        for (_, waker) in self.waits.take() {
            waker.wake();
        }
    }

    /// "Signal abort" (DOM §3.1): it and what depends on it are marked
    /// before any step runs.
    fn abort(&self, reason: AbortError) {
        if !self.mark(&reason) {
            return;
        }
        let dependents: Vec<_> = self
            .dependents
            .take()
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|d| d.mark(&reason))
            .collect();
        self.kept.take();
        for dependent in &dependents {
            dependent.leave_sources();
        }
        self.run();
        for dependent in dependents {
            dependent.run();
        }
    }
}

/// The *write* end of an abort pair — fires the signal via
/// [`abort`](Self::abort).
///
/// Cloneable: multiple controllers can share the same state through
/// clones, so any clone's `abort()` fires the shared signal. Most
/// apps hold one and pass signals out.
#[derive(Debug, Clone)]
pub struct AbortController {
    state: Rc<AbortState>,
}

impl AbortController {
    /// Create a fresh controller whose signal is not yet aborted.
    pub fn new() -> Self {
        Self {
            state: Rc::new(AbortState::default()),
        }
    }

    /// Produce an [`AbortSignal`] bound to this controller. Call
    /// multiple times to attach the same abort semantics to
    /// independent listeners.
    pub fn signal(&self) -> AbortSignal {
        AbortSignal {
            state: Rc::clone(&self.state),
        }
    }

    /// Fire the abort: its steps run and its waits end. Every listener whose signal was spawned from
    /// this controller will be skipped + removed on the next
    /// dispatch visit. Idempotent — calling twice has no additional
    /// effect.
    pub fn abort(&self) {
        self.abort_with(AbortError::Aborted);
    }

    /// [`abort`](Self::abort) with a `reason` of its own, which
    /// [`AbortSignal::reason`] gives and every wait it ends answers. The
    /// first abort's stays.
    pub fn abort_with(&self, reason: AbortError) {
        self.state.abort(reason);
    }

    /// Has the signal been aborted?
    pub fn is_aborted(&self) -> bool {
        self.state.aborted.get()
    }
}

impl Default for AbortController {
    fn default() -> Self {
        Self::new()
    }
}

/// The *read* end of an abort pair — carried by listeners so
/// dispatch can check whether they should still fire.
///
/// Cheap to clone (`Rc` clone); attach one to each listener you
/// want the controller to govern.
#[derive(Debug, Clone)]
pub struct AbortSignal {
    state: Rc<AbortState>,
}

/// The same signal, as one object on the web: a clone is, another
/// controller's is not.
impl PartialEq for AbortSignal {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.state, &other.state)
    }
}

impl Eq for AbortSignal {}

impl AbortSignal {
    /// Has the backing controller fired?
    pub fn is_aborted(&self) -> bool {
        self.state.aborted.get()
    }

    /// Why it aborted; `None` while it has not.
    pub fn reason(&self) -> Option<AbortError> {
        self.state.reason.borrow().clone()
    }

    /// Run `steps` when it aborts, before [`AbortController::abort`]
    /// returns, after those added earlier: the web's
    /// `signal.addEventListener("abort", …)`. On a signal that has aborted
    /// they never run, as there: ask [`is_aborted`](Self::is_aborted) first.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicBool, Ordering};
    /// use rdom_core::AbortController;
    ///
    /// let controller = AbortController::new();
    /// // A thread reads `stop` between two pieces of its work.
    /// let stop = Arc::new(AtomicBool::new(false));
    /// let tell = stop.clone();
    /// controller.signal().on_abort(move || tell.store(true, Ordering::Relaxed));
    ///
    /// controller.abort();
    /// assert!(stop.load(Ordering::Relaxed));
    /// ```
    pub fn on_abort(&self, steps: impl FnOnce() + 'static) {
        if self.is_aborted() {
            return;
        }
        let mut all = self.state.steps.borrow_mut();
        if all.is_empty() {
            for source in self.state.sources.iter().filter_map(Weak::upgrade) {
                source.kept.borrow_mut().push(Rc::clone(&self.state));
            }
        }
        all.push(Box::new(steps));
    }

    /// A signal that aborts when the first of `signals` does, with its
    /// reason (`AbortSignal.any()`): a click on Cancel or a time limit, say.
    /// One that has aborted makes it aborted from the start.
    pub fn any(signals: impl IntoIterator<Item = AbortSignal>) -> AbortSignal {
        let signals: Vec<_> = signals.into_iter().collect();
        if let Some(reason) = signals.iter().find_map(AbortSignal::reason) {
            let aborted = AbortState::default();
            aborted.mark(&reason);
            return AbortSignal {
                state: Rc::new(aborted),
            };
        }
        // Those of another `any` in its place.
        let mut sources: Vec<Rc<AbortState>> = Vec::new();
        for signal in signals {
            let of_any = signal.state.sources.iter().filter_map(Weak::upgrade);
            let of_any: Vec<_> = of_any.collect();
            match of_any.is_empty() {
                true => sources.push(signal.state),
                false => sources.extend(of_any),
            }
        }
        let state = Rc::new(AbortState {
            sources: sources.iter().map(Rc::downgrade).collect(),
            ..Default::default()
        });
        for source in sources {
            let mut dependents = source.dependents.borrow_mut();
            dependents.retain(|d| d.strong_count() > 0);
            dependents.push(Rc::downgrade(&state));
        }
        AbortSignal { state }
    }

    /// Wait for `future` until the signal aborts: its answer, or the
    /// [`reason`](Self::reason) and `future` is dropped, which ends a request
    /// or a query of most crates. As a web API given a `signal` does; one
    /// that has aborted starts nothing.
    ///
    /// ```
    /// # use rdom_core::{AbortController, AbortError};
    /// # async fn load() -> u32 { 7 }
    /// # async fn show() {
    /// let controller = AbortController::new();
    /// match controller.signal().until_aborted(load()).await {
    ///     Ok(answer) => assert_eq!(answer, 7),
    ///     Err(AbortError::TimedOut) => { /* say so */ }
    ///     Err(_) => { /* nobody wants it any more */ }
    /// }
    /// # }
    /// ```
    pub fn until_aborted<F: IntoFuture>(
        &self,
        future: F,
    ) -> impl Future<Output = std::result::Result<F::Output, AbortError>> + use<F> {
        let id = self.state.next_wait.get();
        self.state.next_wait.set(id + 1);
        UntilAborted {
            signal: self.clone(),
            id,
            future: Some(Box::pin(future.into_future())),
        }
    }
}

/// The wait of [`AbortSignal::until_aborted`].
struct UntilAborted<F> {
    signal: AbortSignal,
    id: u64,
    /// Gone once it has answered or the signal has aborted.
    future: Option<Pin<Box<F>>>,
}

impl<F: Future> Future for UntilAborted<F> {
    type Output = std::result::Result<F::Output, AbortError>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(reason) = self.signal.reason() {
            self.future = None;
            return Poll::Ready(Err(reason));
        }
        let future = self.future.as_mut().expect("polled after it answered");
        if let Poll::Ready(answer) = future.as_mut().poll(cx) {
            self.future = None;
            return Poll::Ready(Ok(answer));
        }
        // What it waits for may have aborted the signal itself.
        if let Some(reason) = self.signal.reason() {
            self.future = None;
            return Poll::Ready(Err(reason));
        }
        let mut waits = self.signal.state.waits.borrow_mut();
        match waits.iter_mut().find(|(id, _)| *id == self.id) {
            Some((_, waker)) => waker.clone_from(cx.waker()),
            None => waits.push((self.id, cx.waker().clone())),
        }
        Poll::Pending
    }
}

impl<F> Drop for UntilAborted<F> {
    fn drop(&mut self) {
        let mut waits = self.signal.state.waits.borrow_mut();
        waits.retain(|(id, _)| *id != self.id);
    }
}

#[cfg(test)]
#[path = "abort_tests.rs"]
mod tests;
