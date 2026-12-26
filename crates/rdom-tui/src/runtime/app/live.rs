//! [`App::run`] and its loop: wait for the terminal's input, or for what
//! another thread wakes it with; route it, tick, run what is due
//! (`event_loop`) and draw.

use std::io::{self, Stdout};
use std::panic::{self, AssertUnwindSafe};
use std::time::{Duration, Instant};

use super::App;
use super::redraw::Redraw;
use crate::render::backend::Backend;
use crate::render::backend_crossterm::{CrosstermBackend, leave_tui_mode};
use crate::runtime::input::{Input, InputReader, Signal};

impl App<CrosstermBackend<Stdout>> {
    /// Ask the terminal for what only rdom's own reader takes.
    #[cfg(unix)]
    pub(super) fn enter_run_modes(&self) -> io::Result<()> {
        use crate::render::backend_crossterm::{enter_all_keys, enter_theme_reports};
        let mut stdout = io::stdout();
        enter_theme_reports(&mut stdout)?;
        match self.modifier_keys {
            true => enter_all_keys(&mut stdout),
            false => Ok(()),
        }
    }

    /// Block until exit. Runs the event loop: read the terminal's input,
    /// route events, tick, cascade + layout + paint when dirty. Exits on
    /// `ControlFlow::Quit`, Ctrl-C (which a `beforeunload` listener at the
    /// root can hold), `AppContext::quit()`, or an error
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
    /// **Work beside the app.** A result from another thread
    /// ([`AppHandle::inject`](super::AppHandle::inject), a task that
    /// [`TuiTimers::spawn`](crate::TuiTimers::spawn) began) ends the wait for
    /// input, so it shows at once; on other platforms than Unix, at the next
    /// tick. When `run` returns, the tasks left are dropped, after the
    /// terminal is restored.
    ///
    /// **Theme changes.** On Unix `run` enables DEC mode 2031, so a
    /// terminal that supports it reports a switch between its light and
    /// dark themes; the preferred scheme follows and the tree restyles
    /// (unless the app set the scheme).
    ///
    /// **Modifier keys** alone are reported when the app asks
    /// ([`App::with_modifier_keys`]).
    pub fn run(mut self) -> io::Result<()> {
        let mut input = InputReader::open()?;
        // The terminal's color scheme and how it takes pictures, asked
        // before the first frame.
        self.ask_terminal(&mut input);
        #[cfg(unix)]
        {
            let wake = input.waker()?;
            // A call to an `AppHandle`, a woken task, a loaded picture.
            self.shared.set_wake(Some(wake.clone()));
            // What each frame sends must not hang on how fast a thread is.
            if !self.virtual_clock && self.recorder.is_none() {
                self.terminal.uploads_mut().in_background(wake);
            }
        }
        #[cfg(unix)]
        self.enter_run_modes()?;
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
            self.turn_loop(&mut input, |app, signal| {
                #[cfg(unix)]
                app.on_signal(signal)?;
                #[cfg(not(unix))]
                let _ = (app, signal);
                Ok(())
            })
        }));

        // Whether we exited normally or via panic, restore the
        // terminal now. The TerminalGuard drop would also do this,
        // but explicitly doing it here keeps the ordering clear
        // (restore → propagate the Result / panic).
        let mut stdout = io::stdout();
        let _ = leave_tui_mode(&mut stdout);
        self.shared.set_wake(None);
        let loop_result = self.drop_tasks(loop_result);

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
    /// Turn the loop over `input` until the app quits or the input fails.
    fn turn_loop(
        &mut self,
        input: &mut InputReader,
        on_signal: impl Fn(&mut Self, Signal) -> io::Result<()>,
    ) -> io::Result<()> {
        self.draw_if_dirty()?;
        self.terminal.service_images()?;
        self.release_pictures();
        // When the wait for input is over that a wake, an image being
        // written or work that is ready cut short: none is input, nor puts
        // off a tick.
        let mut due = None;
        // When the frame that was put off may be drawn.
        let mut owed: Option<Instant> = None;
        let frame = Duration::from_millis(u64::from(self.animation_frame_ms));
        loop {
            self.drain_handle_signals();
            if self.should_quit {
                break;
            }

            let now = Instant::now();
            let wait_until = now + self.compute_poll_timeout();
            let wait_until = due.take().map_or(wait_until, |d| wait_until.min(d));
            let hurry = self.terminal.uploads_mut().has_to_write()
                || self.scheduler.borrow().has_ready_work();
            let frame_due = owed.take().filter(|o| *o < wait_until);
            let timeout = match hurry {
                true => Duration::ZERO,
                false => frame_due
                    .unwrap_or(wait_until)
                    .saturating_duration_since(now),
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
                    let next_is_wake = next == Input::Wake;
                    if !next_is_wake {
                        due = None;
                    }
                    // Multi-click / type-ahead windows read the
                    // scheduler clock; sync it per event so a
                    // drained burst does not share one stale
                    // instant (`advance` never comes through
                    // here, so it stays deterministic).
                    self.scheduler.borrow_mut().set_now(Instant::now());
                    match next {
                        Input::Signal(signal) => on_signal(self, signal)?,
                        other => self.handle_input(other),
                    }
                    // What woke the loop has its turn now, however often a
                    // thread does it; input that came as well is next.
                    if next_is_wake {
                        break;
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
                if due.is_some_and(|d| d <= Instant::now()) {
                    due = None;
                    self.tick();
                }
            } else if (hurry || frame_due.is_some()) && now < wait_until {
                due = Some(wait_until);
            } else {
                self.tick();
            }
            // M3: advance the scheduler clock and pump expired
            // work. Microtasks drain after every chunk so that
            // chained queue_microtask calls during a callback
            // run before the next paint, matching HTML spec.
            // Wakes come as often as threads like; the screen shows a frame
            // at a time (HTML §8.1.7.3, a rendering opportunity).
            let next_frame = self.terminal.drawn_at().map(|at| at + frame);
            let next_frame = next_frame.filter(|at| due.is_some() && Instant::now() < *at);
            self.pump_scheduler(next_frame.is_none());
            self.service_autoscroll();
            self.drain_handle_injections();
            // A redraw asked for by what ended the wait.
            self.drain_handle_signals();
            if next_frame.is_none() || self.should_quit {
                self.draw_if_dirty()?;
            } else {
                owed = next_frame;
            }
            self.terminal.service_images()?;
            self.release_pictures();
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[path = "live_tests.rs"]
mod tests;
