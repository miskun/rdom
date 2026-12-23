//! The event loop of an [`App`]: [`App::run`] (poll the terminal's
//! input, route, tick, draw), the poll timeout that wakes it for the next timer, caret
//! blink, smooth-scroll step or autoscroll tick, the scheduler pump, the
//! virtual clock of [`App::advance`], the tick handler and the
//! [`AppHandle`](super::AppHandle) drains.

use std::io::{self, Stdout};
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::autoscroll::AUTOSCROLL_PERIOD;
use super::redraw::Redraw;
use super::{App, AppContext, ControlFlow};
use crate::render::backend::Backend;
use crate::render::backend_crossterm::{CrosstermBackend, leave_tui_mode};
use crate::runtime::input::InputReader;

/// How often the loop looks for loaded pictures while any is loading.
const IMAGE_POLL: Duration = Duration::from_millis(50);

impl App<CrosstermBackend<Stdout>> {
    /// Block until exit. Runs the event loop: read the terminal's input,
    /// route events, tick, cascade + layout + paint when dirty. Exits on
    /// `ControlFlow::Quit`, Ctrl-C, `AppContext::quit()`, or an error
    /// reading the terminal (it closed).
    ///
    /// On exit, the terminal is restored via [`leave_tui_mode`].
    /// This is also guaranteed on panic — the `Drop` impl on `App`
    /// runs it if `run` unwinds.
    ///
    /// **Input.** On Unix rdom reads the terminal itself (stdin, or
    /// `/dev/tty` when stdin is redirected), parsing keys, mouse, paste
    /// and focus into crossterm's `Event` types, plus the terminal's
    /// replies and reports; elsewhere it uses crossterm's reader.
    ///
    /// **Startup color-scheme query.** Before the first frame, unless
    /// the app set a scheme ([`App::with_color_scheme`] /
    /// [`App::set_color_scheme`]), `run` asks the terminal for its
    /// background (OSC 11, then DA1 to mark the end of the replies) on
    /// Unix when stdout is a terminal. It waits up to 200 ms for a reply
    /// to begin — that is the worst case for a terminal that answers
    /// neither query — and up to 800 ms more once one has (a slow link);
    /// a terminal that answers DA1 ends the wait at once. Keys typed
    /// during the wait are kept and handled after it; a reply arriving
    /// later is still taken as the terminal's answer. The reported
    /// background picks the preferred scheme
    /// ([`App::detected_background`]); no answer leaves it dark.
    ///
    /// **Pictures.** In the same exchange a terminal that draws pictures in
    /// pixels is offered a file of one, in the temporary directory. If it
    /// can read it, being on this machine, larger ones are handed over the
    /// same way: files only this user can read, which the terminal deletes.
    /// Large pictures are made ready on threads of their own and written
    /// between frames; until one is there, the one before it or its half
    /// blocks show, and the app answers input.
    ///
    /// **Theme changes.** On Unix `run` enables DEC mode 2031, so a
    /// terminal that supports it reports a switch between its light and
    /// dark themes; the preferred scheme follows and the tree restyles
    /// (unless the app set the scheme).
    pub fn run(mut self) -> io::Result<()> {
        let mut input = InputReader::open()?;
        // The terminal's color scheme and how it takes pictures, asked
        // before the first frame.
        self.ask_terminal(&mut input);
        // What each frame sends must not hang on how fast a thread is.
        #[cfg(unix)]
        if !self.virtual_clock && self.recorder.is_none() {
            let wake = input.waker()?;
            self.terminal.uploads_mut().in_background(wake);
        }
        #[cfg(unix)]
        crate::render::backend_crossterm::enter_theme_reports(&mut io::stdout())?;
        // Initial paint — user should see something even before any
        // event fires.
        self.redraw.note(Redraw::Cascade);

        // Wrap the whole loop in catch_unwind. If a listener panics
        // mid-handler, the terminal state is still restored via the
        // `TerminalGuard` held in `self.guard` (dropped on unwind),
        // then we resume_unwind to propagate the panic to the
        // caller with a usable shell behind it.
        //
        // AssertUnwindSafe: `App` holds Rc-based state (Tree,
        // DirtyTracker observers) that Rust's unwind-safety
        // analysis flags as !UnwindSafe. In practice the loop body
        // either completes the iteration or panics; there's no
        // "partial" state the caller can inspect after a panic
        // (we re-panic). Explicit assertion is appropriate.
        let loop_result = panic::catch_unwind(AssertUnwindSafe(|| -> io::Result<()> {
            self.draw_if_dirty()?;
            self.terminal.service_images()?;
            self.release_pictures();
            // When the wait for input is over that a wake, or an image being
            // written, cut short: neither is input, nor puts off a tick.
            let mut due = None;
            loop {
                self.drain_handle_signals();
                if self.should_quit {
                    break;
                }

                let now = std::time::Instant::now();
                let wait_until = now + self.compute_poll_timeout();
                let wait_until = due.take().map_or(wait_until, |d| wait_until.min(d));
                let writes = self.terminal.uploads_mut().has_to_write();
                let timeout = match writes {
                    true => Duration::ZERO,
                    false => wait_until.saturating_duration_since(now),
                };
                if input.poll(timeout)? {
                    due = Some(wait_until);
                    // Drain ALL currently-queued input before
                    // drawing. At ~100Hz mouse motion, processing
                    // one event then drawing then processing the
                    // next means each paint (which can be 80ms+
                    // for a complex scene) lets ~8 motion events
                    // queue up. The hover state visibly lags
                    // behind the cursor. Draining collapses a
                    // burst into a single paint that reflects the
                    // final state — same pattern ratatui apps
                    // use. We still bound the drain to whatever's
                    // queued right now: an infinite tight drain
                    // would starve drawing if events arrive
                    // faster than we can drain.
                    while let Some(next) = input.next() {
                        crate::rdom_trace!("input: {next:?}");
                        if next != crate::runtime::input::Input::Wake {
                            due = None;
                        }
                        // Multi-click / type-ahead windows read the
                        // scheduler clock; sync it per event so a
                        // drained burst does not share one stale
                        // instant (`advance` never comes through
                        // here, so it stays deterministic).
                        self.scheduler
                            .borrow_mut()
                            .set_now(std::time::Instant::now());
                        match next {
                            #[cfg(unix)]
                            crate::runtime::input::Input::Signal(signal) => {
                                self.on_signal(signal)?;
                            }
                            other => self.handle_input(other),
                        }
                        // Zero-timeout poll: only continue if
                        // another input is already buffered. As
                        // soon as the queue drains we exit the
                        // loop and proceed to draw.
                        if !input.poll(Duration::ZERO)? {
                            break;
                        }
                    }
                    // Woken again and again: the tick has its time still.
                    if due.is_some_and(|d| d <= std::time::Instant::now()) {
                        due = None;
                        self.tick();
                    }
                } else if writes && now < wait_until {
                    due = Some(wait_until);
                } else {
                    self.tick();
                }
                // M3: advance the scheduler clock and pump expired
                // work. Microtasks drain after every chunk so that
                // chained queue_microtask calls during a callback
                // run before the next paint, matching HTML spec.
                self.pump_scheduler();
                self.service_autoscroll();
                self.drain_handle_injections();
                self.draw_if_dirty()?;
                self.terminal.service_images()?;
                self.release_pictures();
            }
            Ok(())
        }));

        // Whether we exited normally or via panic, restore the
        // terminal now. The TerminalGuard drop would also do this,
        // but explicitly doing it here keeps the ordering clear
        // (restore → propagate the Result / panic).
        let mut stdout = io::stdout();
        let _ = leave_tui_mode(&mut stdout);

        match loop_result {
            Ok(inner_result) => inner_result?,
            Err(payload) => panic::resume_unwind(payload),
        }
        // A recording that stopped part-way says so, after the terminal is
        // back (`with_recorder`).
        if let Some(e) = self.recorder.as_ref().and_then(|r| r.error()) {
            return Err(io::Error::new(e.kind(), format!("recording stopped: {e}")));
        }
        Ok(())
    }
}

impl<B: Backend> App<B> {
    /// Compute the right `poll` timeout based on the next
    /// scheduled deadline + tick rate + animation frame budget.
    /// When the scheduler has nothing pending, this is just
    /// the tick rate — preserves the original idle behavior.
    fn compute_poll_timeout(&self) -> Duration {
        let now = std::time::Instant::now();
        let to_deadline = self
            .scheduler
            .borrow()
            .next_deadline()
            .map(|d| d.saturating_duration_since(now))
            .unwrap_or(self.tick_rate);
        // If we have pending rAF callbacks (= an animation
        // frame is queued), tighten to the frame budget.
        // So does a running transition or animation (it steps each frame).
        let frame_floor = if self.scheduler.borrow().has_active_raf()
            || self.animations.needs_frames(self.scheduler.borrow().now())
        {
            Duration::from_millis(self.animation_frame_ms as u64)
        } else {
            self.tick_rate
        };
        let mut base = to_deadline.min(frame_floor).min(self.tick_rate);
        if let Some(flip) = self.prelude.caret_blink.next_deadline() {
            base = base.min(flip.saturating_duration_since(now));
        }
        // A stepped animation's next step, an event-only animation's next
        // event (C12G-FRAME-COST).
        if let Some(wake) = self.animations.next_wake(now) {
            base = base.min(wake.saturating_duration_since(now));
        }
        if let Some(step) = self.prelude.smooth_scroll_next {
            base = base.min(step.saturating_duration_since(now));
        }
        // A picture shows soon after it is loaded, however slow the ticks.
        if self.images_loading() {
            base = base.min(IMAGE_POLL);
        }
        // While a drag-autoscroll is armed, wake at least once per period so the
        // tick fires even with the pointer held still (no new input events).
        if self.autoscroll.pointer.is_some() {
            base.min(AUTOSCROLL_PERIOD)
        } else {
            base
        }
    }

    /// Pump the scheduler: advance the clock, drain microtasks,
    /// fire expired timeouts/intervals, drain microtasks again
    /// (callbacks may queue them), then drain rAF before paint.
    fn pump_scheduler(&mut self) {
        // Sync the clock to wall time — production only ever
        // moves forward; tests use the virtual-clock API
        // (`advance`) directly.
        self.scheduler
            .borrow_mut()
            .set_now(std::time::Instant::now());
        self.pump_due();
    }

    /// Drain everything due at the scheduler's *current* clock — microtasks,
    /// expired timeouts/intervals, then rAF — without touching the clock.
    /// `pump_scheduler` (live loop) syncs the clock to wall time first;
    /// `advance` (headless/test) moves the virtual clock first. Both then call
    /// this so the drain order is identical.
    fn pump_due(&mut self) {
        use crate::runtime::timers as t;
        // Microtasks first, in case a previous handler queued
        // one and we haven't drained yet.
        let sched = self.scheduler.clone();
        // One checkpoint for anything queued since the last task; each
        // pump then checkpoints after every callback it runs (HTML
        // §8.1.7.3), so nothing is left for a trailing drain.
        // The callbacks count as having touched the App only when they
        // left evidence of a change (`P7G-TICK-TOUCHED-1`): an interval
        // that fires and changes nothing leaves the next frame's
        // whole-tree checks skipped.
        let before = self.change_evidence();
        t::drain_microtasks(&sched, &mut self.dom);
        t::pump_timeouts(&sched, &mut self.dom);
        let due = sched.borrow().drain_expired_interval_ids();
        t::pump_intervals(&sched, &mut self.dom, &due);
        t::pump_raf(&sched, &mut self.dom);
        self.prelude.touched |= self.change_evidence() != before;
    }

    /// Evidence that code the App ran changed what the frame's
    /// whole-tree checks read (`P7G-TICK-TOUCHED-1`): the mutation
    /// records the dirty tracker observed, and the runtime-managed
    /// `TuiExt` writes no mutation reports (`runtime::state_writes`:
    /// scroll offsets through the scroll API, smooth scrolls, custom
    /// validity). Compared before and after a callback.
    fn change_evidence(&self) -> (u64, u64) {
        (
            self.tracker.records_seen(),
            crate::runtime::state_writes::generation(),
        )
    }

    /// Advance the virtual scheduler clock by `ms` and service everything that
    /// comes due, then redraw if dirty. For **headless / simulation / test**
    /// drivers that don't run the live [`run`](Self::run) loop (which syncs to
    /// wall time). Runs what the loop runs while no input arrives, in virtual
    /// time: the tick handler once per elapsed tick period
    /// ([`with_tick_rate`](Self::with_tick_rate), counted from the first
    /// `advance`), timeouts, intervals, rAF and microtasks whose deadline
    /// falls within the elapsed window, drag autoscroll, the closures queued
    /// by [`AppHandle::inject`](super::AppHandle::inject), and the handle's
    /// redraw and quit requests ([`quit_requested`](Self::quit_requested)) —
    /// making timer-driven runtime behavior (animations, autoscroll) and
    /// handler-queued work (stylesheet intents) deterministically testable.
    /// `advance(0)` finishes the current loop iteration without moving the
    /// clock. Advance one period at a time to step a repeating timer
    /// tick-by-tick. Pair with [`with_virtual_clock`](Self::with_virtual_clock)
    /// so a frame drawn before the first `advance` reads no wall time either.
    pub fn advance(&mut self, ms: u64) -> io::Result<()> {
        self.virtual_clock = true;
        let _current = crate::runtime::timers::SchedulerGuard::install(&self.scheduler);
        let now = self.scheduler.borrow().now();
        let target = now + std::time::Duration::from_millis(ms);
        // Each elapsed tick period: the work due by then, then the tick,
        // as the live loop's idle iterations run them. A zero tick rate
        // fires none, as in the loop.
        let period = self.tick_rate;
        if !period.is_zero() {
            let mut next_tick = *self.next_tick.get_or_insert(now + period);
            while next_tick <= target {
                self.scheduler.borrow_mut().set_now(next_tick);
                self.pump_due();
                self.tick();
                next_tick += period;
            }
            self.next_tick = Some(next_tick);
        }
        self.scheduler.borrow_mut().set_now(target);
        self.pump_due();
        self.service_autoscroll();
        self.drain_handle_injections();
        self.drain_handle_signals();
        self.draw_if_dirty()
    }

    /// Whether the app asked to stop: a tick handler returned
    /// [`ControlFlow::Quit`] or called
    /// `AppContext::quit`, or an [`AppHandle::quit`](super::AppHandle::quit)
    /// was taken by [`advance`](Self::advance). [`run`](Self::run) returns
    /// on it; a driver that steps the app itself reads it here.
    pub fn quit_requested(&self) -> bool {
        self.should_quit
    }

    /// Fire the tick handler, if any. No-op when
    /// unset.
    pub(crate) fn tick(&mut self) {
        let Some(mut cb) = self.on_tick.take() else {
            return;
        };
        // Touched only on evidence of a change: the documented pattern of
        // draining an (often empty) channel here must not walk the tree
        // every tick (`P7G-TICK-TOUCHED-1`).
        let before = self.change_evidence();
        // Install the scheduler thread-local so tick handlers
        // can use the `TuiTimers` extension surface too (apps
        // that schedule fade-outs from a tick callback, etc.).
        let _scheduler_guard = crate::runtime::timers::SchedulerGuard::install(&self.scheduler);
        let (queued, intents) = {
            let mut ctx = AppContext::new(&mut self.dom, &mut self.stylesheet_ids);
            let flow = cb(&mut ctx);
            self.redraw.note_if(ctx.redraw_requested, Redraw::Cascade);
            // A `request_redraw` may follow a direct `TuiExt` write.
            self.prelude.touched |= ctx.redraw_requested;
            self.should_quit |= ctx.quit_requested || flow == ControlFlow::Quit;
            (
                std::mem::take(&mut ctx.queued_dispatches),
                std::mem::take(&mut ctx.stylesheet_intents),
            )
        };
        self.apply_stylesheet_intents(intents);
        self.on_tick = Some(cb);
        // Fire queued dispatches now — after the tick returns but
        // before the next event poll, matching the HTML microtask
        // queue. Each dispatch may itself mutate the DOM, triggering
        // DirtyTracker updates.
        super::context::run_queued_dispatches(&mut self.dom, queued);
        self.prelude.touched |= self.change_evidence() != before;
    }

    /// Pull flags from the shared state into the local ones. Called
    /// at the top of every loop iteration.
    pub(crate) fn drain_handle_signals(&mut self) {
        if self.shared.redraw_requested.swap(false, Ordering::Relaxed) {
            self.redraw.note(Redraw::Cascade);
        }
        if self.shared.quit_requested.load(Ordering::Relaxed) {
            self.should_quit = true;
        }
    }

    /// Run any injected closures queued by an `AppHandle::inject`.
    pub(crate) fn drain_handle_injections(&mut self) {
        let injections = self.shared.drain_injections();
        if injections.is_empty() {
            return;
        }
        self.note_unreplayable("another thread injected a closure (AppHandle::inject)");
        // As for the tick handler: touched on evidence of a change only.
        let before = self.change_evidence();
        let _current = crate::runtime::timers::SchedulerGuard::install(&self.scheduler);
        let mut queued = Vec::new();
        for f in injections {
            let mut ctx = AppContext::new(&mut self.dom, &mut self.stylesheet_ids);
            f(&mut ctx);
            self.redraw.note_if(ctx.redraw_requested, Redraw::Cascade);
            self.prelude.touched |= ctx.redraw_requested;
            self.should_quit |= ctx.quit_requested;
            queued.extend(std::mem::take(&mut ctx.queued_dispatches));
            let intents = std::mem::take(&mut ctx.stylesheet_intents);
            self.apply_stylesheet_intents(intents);
        }
        super::context::run_queued_dispatches(&mut self.dom, queued);
        self.prelude.touched |= self.change_evidence() != before;
    }
}
