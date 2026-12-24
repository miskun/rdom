//! Tasks on an [`App`]'s side (`runtime::tasks`): the checkpoint after each
//! thing that ran code of the app, how many tasks are left, waiting for them
//! without a terminal, and dropping them at the end.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::App;
use crate::render::backend::Backend;

/// Ends a wait of [`App::wait_until`]. Its own, not `Thread::unpark`: code of
/// the app that blocks this thread would use that up.
#[derive(Default)]
struct Woke {
    set: Mutex<bool>,
    changed: Condvar,
}

impl Woke {
    fn set(&self) {
        *self.set.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_one();
    }

    /// Until it was set since the last wait, or `end`.
    fn wait(&self, end: Instant) {
        let left = end.saturating_duration_since(Instant::now());
        let set = self.set.lock().unwrap_or_else(|e| e.into_inner());
        let waited = self.changed.wait_timeout_while(set, left, |set| !*set);
        *waited.unwrap_or_else(|e| e.into_inner()).0 = false;
    }
}

impl<B: Backend> App<B> {
    /// Code of the app has run, as a task in HTML's sense: run its microtasks
    /// (§8.1.7.3), the first turns of the tasks it spawned among them, and
    /// change the stylesheets it asked to.
    pub(super) fn checkpoint(&mut self) {
        crate::runtime::timers::drain_microtasks(&self.scheduler, &mut self.dom);
        self.apply_stylesheet_requests();
    }

    /// How many tasks ([`TuiTimers::spawn`](crate::TuiTimers::spawn)) have
    /// not ended.
    pub fn pending_tasks(&self) -> usize {
        self.scheduler.borrow().tasks.len()
    }

    /// Run the app until `done`, for up to `limit`; whether it is. For
    /// **headless drivers and tests** whose app waits for other threads: it
    /// sleeps until one hands something over
    /// ([`AppHandle`](super::AppHandle), a task, an `<img src>`), no polling
    /// and no guessed delay.
    ///
    /// A virtual clock ([`with_virtual_clock`](Self::with_virtual_clock),
    /// [`advance`](Self::advance)) stands still meanwhile: a task waiting for
    /// a timer needs an [`advance`](Self::advance). On the wall clock timers
    /// and ticks go on as under [`run`](App::run).
    ///
    /// ```
    /// use std::time::Duration;
    /// use rdom_tui::prelude::*;
    ///
    /// let mut dom = TuiDom::new();
    /// let root = dom.root();
    /// let button = dom.create_element("button");
    /// dom.append_child(root, button).unwrap();
    /// dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
    ///     let app = ctx.app_handle();
    ///     std::thread::spawn(move || {
    ///         app.inject(move |ctx| {
    ///             ctx.dom.set_attribute(button, "class", "done").ok();
    ///         });
    ///     });
    /// })
    /// .unwrap();
    ///
    /// let terminal = Terminal::new(TestBackend::new(20, 3)).unwrap();
    /// let mut app = App::with_backend(dom, Stylesheet::new(), terminal)
    ///     .unwrap()
    ///     .with_virtual_clock();
    /// app.handle().inject(move |ctx| {
    ///     ctx.dom.node_mut(button).click();
    /// });
    /// let done = |app: &App<TestBackend>| app.dom().has_class(button, "done");
    /// assert!(app.wait_until(Duration::from_secs(5), done).unwrap());
    /// ```
    ///
    /// For the tasks it spawned: `|app| app.pending_tasks() == 0`.
    pub fn wait_until(
        &mut self,
        limit: Duration,
        mut done: impl FnMut(&Self) -> bool,
    ) -> io::Result<bool> {
        let woken = Arc::new(Woke::default());
        let w = woken.clone();
        let wake = self.shared.set_wake(Some(Arc::new(move || w.set())));
        let ends = Instant::now() + limit;
        // When the next tick is due, however often a wake comes before.
        let mut due = None;
        let answer = loop {
            if let Err(e) = self.round() {
                break Err(e);
            }
            if done(self) {
                break Ok(true);
            }
            let now = Instant::now();
            if now >= ends {
                break Ok(false);
            }
            let until = if self.virtual_clock {
                ends
            } else {
                let next = now + self.compute_poll_timeout();
                let next = due.map_or(next, |d| next.min(d));
                due = Some(next);
                next.min(ends)
            };
            if !self.scheduler.borrow().has_ready_work() {
                woken.wait(until);
            }
            if due.is_some_and(|d| d <= Instant::now()) {
                due = None;
                self.tick();
            }
        };
        self.shared.set_wake(wake);
        answer
    }

    /// One round of the loop in which no input came.
    fn round(&mut self) -> io::Result<()> {
        if self.virtual_clock {
            return self.advance(0);
        }
        self.start();
        self.pump_scheduler(true);
        self.service_autoscroll();
        self.drain_handle_injections();
        self.drain_handle_signals();
        self.draw_if_dirty()
    }

    /// Drop the tasks that are left once the terminal is restored. What they
    /// hold may panic in turn: that ends the app only if nothing did before.
    pub(super) fn drop_tasks<T>(
        &mut self,
        result: std::thread::Result<T>,
    ) -> std::thread::Result<T> {
        let left = self.scheduler.borrow_mut().tasks.take();
        let dropped = panic::catch_unwind(AssertUnwindSafe(|| drop(left)));
        result.and_then(|result| dropped.map(|()| result))
    }
}
