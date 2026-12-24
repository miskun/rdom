//! `AppHandle` — cross-thread / cross-task handle to the running
//! `App`.
//!
//! `App::run` is sync and single-threaded. Apps that need to push
//! data into the event loop from elsewhere (watch streams,
//! tokio tasks, timer threads, IPC) clone an `AppHandle` and call
//! [`request_redraw`], [`quit`], or [`inject`] from the other
//! thread. The main loop picks up the changes on the next
//! iteration.
//!
//! ## When it takes effect
//!
//! On Unix a call ends the loop's wait for input, so its effect is on
//! screen at once. On other platforms the wait for input cannot be ended
//! from outside: there it is taken up at the next tick
//! ([`App::with_tick_rate`](super::App::with_tick_rate), 50 ms by default).
//!
//! A listener gets a handle from
//! [`TuiTimers::app_handle`](crate::TuiTimers::app_handle).
//!
//! [`request_redraw`]: AppHandle::request_redraw
//! [`quit`]: AppHandle::quit
//! [`inject`]: AppHandle::inject

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use super::AppContext;
use crate::render::graphics::Wake;
use crate::runtime::tasks::Woken;

/// Closures injected into the loop must be `Send + 'static`:
/// they're built on one thread and run on the main thread at a
/// later point.
type Injection = Box<dyn FnOnce(&mut AppContext<'_>) + Send + 'static>;

/// Shared state behind an `AppHandle`. Stored in an `Arc` so
/// handle clones all see the same flags.
pub(crate) struct AppShared {
    pub(super) redraw_requested: AtomicBool,
    pub(super) quit_requested: AtomicBool,
    inject_queue: Mutex<Vec<Injection>>,
    /// The tasks to go on with.
    woken: Mutex<Woken>,
    /// Ends the wait of the loop; `None` while nothing waits.
    wake: Mutex<Option<Wake>>,
}

impl AppShared {
    /// For an `App` of the thread that calls.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            redraw_requested: AtomicBool::new(false),
            quit_requested: AtomicBool::new(false),
            inject_queue: Mutex::default(),
            woken: Mutex::new(Woken::new()),
            wake: Mutex::default(),
        })
    }

    pub(crate) fn woken(&self) -> MutexGuard<'_, Woken> {
        self.woken.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// End the loop's wait, from any thread. What it is to find is stored
    /// before.
    pub(crate) fn wake(&self) {
        let wake = self.wake.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// How to end the wait from now on, and how it was ended until now. Calls
    /// made before are answered with one wake.
    pub(super) fn set_wake(&self, wake: Option<Wake>) -> Option<Wake> {
        let mut current = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        let before = std::mem::replace(&mut *current, wake);
        drop(current);
        self.wake();
        before
    }

    /// Drain the inject queue, returning the pending closures. The
    /// caller runs each against an `AppContext` borrowed against
    /// the DOM.
    pub(super) fn drain_injections(&self) -> Vec<Injection> {
        let mut q = self.inject_queue.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *q)
    }
}

/// Clone-able, `Send + Sync` handle to poke the running `App`
/// from a background thread / async task.
///
/// For work that blocks (a big file, heavy computing): a thread does it and
/// [`inject`](Self::inject)s the result. Work that is `async` needs no
/// handle: [`TuiTimers::spawn`](crate::TuiTimers::spawn) waits for it in the
/// listener.
#[derive(Clone)]
pub struct AppHandle {
    pub(super) shared: Arc<AppShared>,
}

impl AppHandle {
    pub(crate) fn from_shared(shared: Arc<AppShared>) -> Self {
        Self { shared }
    }

    /// Request the runtime paint on its next iteration — a frame that
    /// re-cascades the whole tree, lays out and paints. Thread-safe. A
    /// change to the DOM needs none.
    pub fn request_redraw(&self) {
        self.shared.redraw_requested.store(true, Ordering::Relaxed);
        self.shared.wake();
    }

    /// Ask the runtime to exit the loop. Thread-safe.
    pub fn quit(&self) {
        self.shared.quit_requested.store(true, Ordering::Relaxed);
        self.shared.wake();
    }

    /// Run `f` on the loop thread at the next iteration. The
    /// closure receives a fresh `AppContext` scoped to the loop's
    /// exclusive DOM borrow — so it can mutate the tree, request
    /// redraws, or call `quit()`.
    ///
    /// For a thread that hands over what it made:
    ///
    /// ```
    /// use rdom_tui::prelude::*;
    ///
    /// let mut dom = TuiDom::new();
    /// let root = dom.root();
    /// let button = dom.create_element("button");
    /// let rows = dom.create_element("p");
    /// dom.append_child(root, button).unwrap();
    /// dom.append_child(root, rows).unwrap();
    /// dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
    ///     let app = ctx.app_handle();
    ///     std::thread::spawn(move || {
    ///         let count = 6 * 7; // a big file to read, say
    ///         app.inject(move |ctx| {
    ///             ctx.dom.set_text_content(rows, &format!("{count} rows")).ok();
    ///         });
    ///     });
    /// })
    /// .unwrap();
    /// ```
    pub fn inject<F>(&self, f: F)
    where
        F: FnOnce(&mut AppContext<'_>) + Send + 'static,
    {
        let mut q = self
            .shared
            .inject_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        q.push(Box::new(f));
        drop(q);
        self.shared.wake();
    }
}

// Explicit assertion that AppHandle really is Send + Sync. If this
// ever breaks (e.g., a non-Send field creeps in), compile fails here
// instead of at a user's `spawn()` call.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    fn assert_sync<T: Sync>() {}
    assert_send::<AppHandle>();
    assert_sync::<AppHandle>();
};
