//! Tasks that wait: [`TuiTimers::spawn`](crate::TuiTimers::spawn) and the
//! [`DomHandle`] a task reaches the DOM through (ASYNC, `specs/ASYNC.md`).
//!
//! A task is a future the `App` polls on its own thread, a *turn* at a time.
//! It cannot hold the DOM while it waits, so the `App` lends it for each turn:
//! [`turn`] swaps the DOM into a cell the handles share and swaps it back,
//! also when the task panics.
//!
//! A task's first turn, and one that a callback on the app's thread brings
//! about, is a microtask. One that another thread wakes, or that wakes itself
//! during its turn, comes in the loop's next round ([`Woken`]).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Wake, Waker};
use std::thread::ThreadId;

use super::app::handle::AppShared;
use super::timers::{Scheduler, SharedScheduler, TimerCtx};
use crate::TuiDom;

/// A task of an `App`, never used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TaskId(u64);

struct Task {
    future: Pin<Box<dyn Future<Output = ()>>>,
    waker: Arc<TaskWaker>,
}

/// The tasks of an `App` that have not ended. One is not in here during its
/// turn.
#[derive(Default)]
pub(crate) struct Tasks {
    live: BTreeMap<TaskId, Task>,
    next: u64,
    lent: Rc<Lent>,
}

impl Tasks {
    pub(crate) fn len(&self) -> usize {
        self.live.len()
    }

    /// Take them out, to drop them with nothing borrowed: what they hold may
    /// run code of the app.
    pub(crate) fn take(&mut self) -> impl Sized + use<> {
        std::mem::take(&mut self.live)
    }
}

/// The tasks that were woken and had no turn since.
pub(crate) struct Woken {
    /// The app's thread.
    here: ThreadId,
    /// The task that has its turn.
    running: Option<TaskId>,
    /// Woken by callbacks on the app's thread: microtasks.
    by_callbacks: VecDeque<TaskId>,
    /// To go on with in this round of the loop. What a panic left stays for
    /// the next.
    this_round: VecDeque<TaskId>,
    next_round: Vec<TaskId>,
    /// Another thread woke one: a recording cannot.
    by_another_thread: bool,
}

impl Woken {
    /// For an `App` of the thread that calls.
    pub(super) fn new() -> Self {
        Self {
            here: std::thread::current().id(),
            running: None,
            by_callbacks: VecDeque::new(),
            this_round: VecDeque::new(),
            next_round: Vec::new(),
            by_another_thread: false,
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.by_callbacks.is_empty() && self.this_round.is_empty() && self.next_round.is_empty()
    }

    pub(super) fn next_here(&mut self) -> Option<TaskId> {
        self.by_callbacks.pop_front()
    }

    pub(super) fn begin_round(&mut self) {
        self.this_round.extend(self.next_round.drain(..));
    }

    pub(super) fn next_in_round(&mut self) -> Option<TaskId> {
        self.this_round.pop_front()
    }

    /// Whether another thread woke a task since the last call.
    pub(super) fn take_by_another_thread(&mut self) -> bool {
        std::mem::take(&mut self.by_another_thread)
    }
}

/// Queues its task, from any thread; once until its next turn.
struct TaskWaker {
    id: TaskId,
    shared: Arc<AppShared>,
    queued: AtomicBool,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let mut woken = self.shared.woken();
        let other = std::thread::current().id() != woken.here;
        // Also when it is queued: that turn may find what the thread did.
        woken.by_another_thread |= other;
        // Paired with the swap in `turn`: a wake that finds it queued is
        // answered by that turn, which sees all that was done before the wake.
        if self.queued.swap(true, Ordering::AcqRel) {
            return;
        }
        if !other && woken.running != Some(self.id) {
            woken.by_callbacks.push_back(self.id);
            return;
        }
        woken.next_round.push(self.id);
        drop(woken);
        if other {
            self.shared.wake();
        }
    }
}

/// The DOM during a turn; between turns a spare, which the `App` holds while
/// its own is here. `None` until the first turn.
#[derive(Default)]
struct Lent {
    dom: RefCell<Option<TuiDom>>,
    in_turn: Cell<bool>,
}

/// Lends `dom` for as long as it lives.
struct Turn<'a> {
    lent: Rc<Lent>,
    dom: &'a mut TuiDom,
    shared: Arc<AppShared>,
}

impl<'a> Turn<'a> {
    fn begin(lent: Rc<Lent>, dom: &'a mut TuiDom, shared: Arc<AppShared>, id: TaskId) -> Self {
        assert!(!lent.in_turn.replace(true), "one task has a turn at a time");
        let mut cell = lent.dom.borrow_mut();
        std::mem::swap(cell.get_or_insert_with(TuiDom::new), dom);
        drop(cell);
        shared.woken().running = Some(id);
        Self { lent, dom, shared }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.shared.woken().running = None;
        let mut cell = self.lent.dom.borrow_mut();
        std::mem::swap(cell.as_mut().expect("lent in `begin`"), self.dom);
        drop(cell);
        self.lent.in_turn.set(false);
    }
}

/// See [`TuiTimers::spawn`](crate::TuiTimers::spawn).
pub(super) fn spawn<F>(scheduler: &SharedScheduler, task: F) -> TaskId
where
    F: AsyncFnOnce(DomHandle) + 'static,
{
    let mut s = scheduler.borrow_mut();
    let page = DomHandle {
        lent: s.tasks.lent.clone(),
        scheduler: Rc::downgrade(scheduler),
    };
    let id = TaskId(s.tasks.next);
    s.tasks.next += 1;
    let waker = Arc::new(TaskWaker {
        id,
        shared: s.shared.clone(),
        queued: AtomicBool::new(true),
    });
    let future = Box::pin(async move { task(page).await });
    s.tasks.live.insert(id, Task { future, waker });
    s.queue_turn(id);
    id
}

/// The task that has its turn.
pub(super) fn running(scheduler: &SharedScheduler) -> Option<TaskId> {
    scheduler.borrow().shared.woken().running
}

/// Go on with the task `id` until it waits or ends. Nothing if it has ended.
pub(super) fn turn(scheduler: &SharedScheduler, dom: &mut TuiDom, id: TaskId) {
    let (task, lent, shared) = {
        let mut s = scheduler.borrow_mut();
        let Some(task) = s.tasks.live.remove(&id) else {
            return;
        };
        (task, s.tasks.lent.clone(), s.shared.clone())
    };
    let _turn = Turn::begin(lent, dom, shared, id);
    // Dropped before `_turn`: what it holds may still use the DOM.
    let mut task = task;
    task.waker.queued.swap(false, Ordering::AcqRel);
    let waker = Waker::from(task.waker.clone());
    let polled = task.future.as_mut().poll(&mut Context::from_waker(&waker));
    if polled.is_pending() {
        scheduler.borrow_mut().tasks.live.insert(id, task);
    }
}

/// The page, as a task sees it: what [`TuiTimers::spawn`](crate::TuiTimers::spawn)
/// gives its closure. A task cannot hold the DOM while it waits, since the app
/// changes it meanwhile; it borrows it in between, with [`with`](Self::with).
#[derive(Clone)]
pub struct DomHandle {
    lent: Rc<Lent>,
    /// Weak: the scheduler holds the tasks, which hold this.
    scheduler: Weak<RefCell<Scheduler>>,
}

impl DomHandle {
    /// Use the DOM and the timers, and give back what `f` does. The document
    /// is as the app has made it by now: a [`NodeId`](crate::NodeId) kept
    /// across a wait may name an element that is gone, which is an error from
    /// what uses it.
    ///
    /// ```
    /// # use rdom_tui::{DomHandle, NodeId};
    /// # async fn next_line() -> Option<String> { None }
    /// # async fn follow(page: DomHandle, log: NodeId) {
    /// while let Some(line) = next_line().await {
    ///     page.with(|ctx| {
    ///         let text = ctx.dom.create_text_node(&line);
    ///         ctx.dom.append_child(log, text).ok();
    ///     });
    /// }
    /// # }
    /// ```
    ///
    /// # Panics
    ///
    /// Where [`try_with`](Self::try_with) is an error: outside its task, or
    /// inside another `with`.
    #[track_caller]
    pub fn with<R>(&self, f: impl FnOnce(&mut TimerCtx<'_>) -> R) -> R {
        match self.try_with(f) {
            Ok(answer) => answer,
            Err(why) => panic!("DomHandle::with: {why}"),
        }
    }

    /// [`with`](Self::with) for code that may run where the DOM is not to be
    /// had, a `Drop` say.
    pub fn try_with<R>(&self, f: impl FnOnce(&mut TimerCtx<'_>) -> R) -> Result<R, DomHandleError> {
        if !self.lent.in_turn.get() {
            return Err(DomHandleError::OutsideTask);
        }
        let mut lent = (self.lent.dom.try_borrow_mut()).map_err(|_| DomHandleError::InUse)?;
        let (Some(dom), Some(scheduler)) = (lent.as_mut(), self.scheduler.upgrade()) else {
            return Err(DomHandleError::OutsideTask);
        };
        Ok(f(&mut TimerCtx::new(dom, scheduler)))
    }
}

impl std::fmt::Debug for DomHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DomHandle").finish_non_exhaustive()
    }
}

/// Why [`DomHandle::try_with`] has no DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DomHandleError {
    /// No task of its app has a turn: a listener or a timer that kept a
    /// task's handle (its own context has the DOM), or a value dropped when
    /// the app ended.
    OutsideTask,
    /// A `with` further up has it: use its context.
    InUse,
}

impl std::fmt::Display for DomHandleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::OutsideTask => {
                "used outside a running task; a listener or a timer has the DOM in its context"
            }
            Self::InUse => "used inside another `with`; use that one's context",
        })
    }
}

impl std::error::Error for DomHandleError {}

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
