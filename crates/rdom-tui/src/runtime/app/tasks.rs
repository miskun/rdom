//! Tasks on an [`App`]'s side (`runtime::tasks`): the checkpoint after each
//! thing that ran code of the app, how many tasks are left, waiting for them
//! without a terminal, and dropping them at the end.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::App;
use crate::render::backend::Backend;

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
        let thread = std::thread::current();
        let wake = self
            .shared
            .set_wake(Some(Arc::new(move || thread.unpark())));
        let ends = Instant::now() + limit;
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
            if self.scheduler.borrow().has_ready_work() {
                continue;
            }
            let left = ends - now;
            if self.virtual_clock {
                std::thread::park_timeout(left);
                continue;
            }
            let wait = self.compute_poll_timeout();
            std::thread::park_timeout(wait.min(left));
            if now.elapsed() >= wait {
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
        self.pump_scheduler();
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
