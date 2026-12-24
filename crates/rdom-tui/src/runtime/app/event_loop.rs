//! What a round of an [`App`]'s loop runs, whether [`App::run`] drives it
//! (`live`) or [`App::advance`]: the poll timeout that wakes it for the next timer, caret
//! blink, smooth-scroll step or autoscroll tick, the scheduler pump, the
//! virtual clock of [`App::advance`], the tick handler and the
//! [`AppHandle`](super::AppHandle) drains.

use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::autoscroll::AUTOSCROLL_PERIOD;
use super::redraw::Redraw;
use super::{App, AppContext, ControlFlow};
use crate::render::backend::Backend;

/// How often the loop looks for loaded pictures while any is loading, where
/// their threads cannot wake it (`InputReader::waker`).
const IMAGE_POLL: Duration = Duration::from_millis(50);

impl<B: Backend> App<B> {
    /// Compute the right `poll` timeout based on the next
    /// scheduled deadline + tick rate + animation frame budget.
    /// When the scheduler has nothing pending, this is just
    /// the tick rate — preserves the original idle behavior.
    pub(super) fn compute_poll_timeout(&self) -> Duration {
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
    /// (callbacks may queue them), go on with the tasks that were woken,
    /// then drain rAF before paint.
    pub(super) fn pump_scheduler(&mut self, frame: bool) {
        // Sync the clock to wall time — production only ever
        // moves forward; tests use the virtual-clock API
        // (`advance`) directly.
        self.scheduler
            .borrow_mut()
            .set_now(std::time::Instant::now());
        self.pump_due(frame);
    }

    /// Drain everything due at the scheduler's *current* clock — microtasks,
    /// expired timeouts/intervals, woken tasks, then rAF — without touching the clock.
    /// `pump_scheduler` (live loop) syncs the clock to wall time first;
    /// `advance` (headless/test) moves the virtual clock first. Both then call
    /// this so the drain order is identical.
    fn pump_due(&mut self, frame: bool) {
        use crate::runtime::timers as t;
        crate::runtime::navigation::steps::new_round(&mut self.dom);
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
        let by_another_thread = t::pump_woken(&sched, &mut self.dom);
        if frame {
            t::pump_raf(&sched, &mut self.dom);
        }
        self.prelude.touched |= self.change_evidence() != before;
        self.apply_stylesheet_requests();
        if by_another_thread {
            self.note_unreplayable("another thread woke a task (TuiTimers::spawn)");
        }
    }

    /// Evidence that code the App ran changed what the frame's
    /// whole-tree checks read (`P7G-TICK-TOUCHED-1`): the mutation
    /// records the dirty tracker observed, and the runtime-managed
    /// `TuiExt` writes no mutation reports (`runtime::state_writes`:
    /// scroll offsets through the scroll API, smooth scrolls, custom
    /// validity). Compared before and after a callback.
    pub(super) fn change_evidence(&self) -> (u64, u64) {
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
    /// falls within the elapsed window, a turn of each task that was woken
    /// (after the timers; [`wait_until`](Self::wait_until) waits for one),
    /// drag autoscroll, the closures queued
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
        self.start();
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
                self.pump_due(true);
                self.tick();
                next_tick += period;
            }
            self.next_tick = Some(next_tick);
        }
        self.scheduler.borrow_mut().set_now(target);
        self.pump_due(true);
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
        let queued = {
            let mut ctx = AppContext::new(&mut self.dom, &self.scheduler);
            let flow = cb(&mut ctx);
            self.redraw.note_if(ctx.redraw_requested, Redraw::Cascade);
            // A `request_redraw` may follow a direct `TuiExt` write.
            self.prelude.touched |= ctx.redraw_requested;
            self.should_quit |= ctx.quit_requested || flow == ControlFlow::Quit;
            ctx.queued_dispatches
        };
        self.on_tick = Some(cb);
        // Fire queued dispatches now — after the tick returns but
        // before the next event poll, matching the HTML microtask
        // queue. Each dispatch may itself mutate the DOM, triggering
        // DirtyTracker updates.
        super::context::run_queued_dispatches(&mut self.dom, queued);
        self.checkpoint();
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
            crate::runtime::navigation::steps::new_round(&mut self.dom);
            let mut ctx = AppContext::new(&mut self.dom, &self.scheduler);
            f(&mut ctx);
            self.redraw.note_if(ctx.redraw_requested, Redraw::Cascade);
            self.prelude.touched |= ctx.redraw_requested;
            self.should_quit |= ctx.quit_requested;
            queued.extend(ctx.queued_dispatches);
            self.checkpoint();
        }
        super::context::run_queued_dispatches(&mut self.dom, queued);
        self.checkpoint();
        self.prelude.touched |= self.change_evidence() != before;
    }
}
