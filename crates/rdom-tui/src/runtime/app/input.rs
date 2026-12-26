//! Event intake of an [`App`]: `handle_input` takes one thing the
//! terminal sent (`runtime::input`) — an event, or a reply / report
//! that changes the color scheme — and [`App::handle_event`] routes one
//! crossterm event — keys to the focused element, mouse events through
//! the `Router`, a resize to the document — and folds what the route did
//! into the next frame's work.

use crossterm::event::Event as CtEvent;

use super::App;
use super::redraw::Redraw;
use crate::render::backend::Backend;
use crate::runtime::input::Input;
use crate::runtime::router::RouteOutcome;
use crate::{TuiDispatchExt, TuiEvent};

impl<B: Backend> App<B> {
    /// Fold a mouse route's outcome into the next frame's work
    /// (`P7G-ROUTE-REDRAW-1`): the router's own work — a hover change,
    /// a scrollbar press, a selection drag — lays out and repaints (a
    /// wheel tick that only scrolled moves the scrolled boxes,
    /// `Redraw::Scroll`), cascading only the dirty tracker's roots (the
    /// elements whose `:hover` / `:focus` flipped); a listener's
    /// `request_redraw` cascades the whole tree.
    pub(super) fn note_route(&mut self, outcome: RouteOutcome) {
        self.redraw
            .note_if(outcome.redraw_requested, Redraw::Scroll);
        self.redraw.note_if(outcome.needs_layout(), Redraw::Layout);
        self.redraw
            .note_if(outcome.cascade_requested, Redraw::Cascade);
        self.should_quit |= outcome.quit_requested;
    }

    /// Take one input from the terminal: an event is routed
    /// ([`Self::handle_event`]); a background color (an OSC 11 reply
    /// later than the startup query's wait) or a mode 2031 theme report
    /// changes the preferred color scheme unless the app set it; a DA1
    /// reply (the end of a late startup exchange) is nothing.
    pub(crate) fn handle_input(&mut self, input: Input) {
        match input {
            Input::Event(event) => self.handle_event(event),
            Input::Background(background) => {
                self.note_unreplayable("the terminal reported its background");
                self.note_terminal_background(background)
            }
            Input::ColorScheme(scheme) => {
                self.note_unreplayable("the terminal reported its color scheme");
                self.note_terminal_scheme(scheme)
            }
            Input::DeviceAttributes | Input::Wake => {}
            // Not in a recording: it changes how pixels are sent, not a cell.
            Input::Graphics { id, ok } => self.terminal.uploads_mut().answered(id, ok),
            // `run` acts on a signal before it gets here (`signals`); a
            // continue that comes this way still redraws.
            Input::Signal(crate::runtime::input::Signal::Continue) => self.redraw_whole(),
            Input::Signal(_) => {}
        }
    }

    /// Mark in the recording, if any, what it cannot replay.
    pub(crate) fn note_unreplayable(&mut self, what: &str) {
        if let Some(r) = self.recorder.as_mut() {
            r.unreplayable(self.scheduler.borrow().now(), what);
        }
    }

    /// Process one crossterm event. Routes mouse events through
    /// `Router`; dispatches key events to the focused element;
    /// marks redraw on resize. The microtasks its listeners queued have run
    /// when it returns.
    ///
    /// Public so apps that want a custom event loop (e.g.
    /// integrating with an external runtime) can drive the App
    /// via this + [`Self::draw_if_dirty`] instead of [`Self::run`].
    pub fn handle_event(&mut self, event: CtEvent) {
        self.start();
        crate::runtime::navigation::steps::new_round(&mut self.dom);
        // Install the scheduler thread-local so listener callbacks
        // can call ctx.set_timeout(...) etc. through the `TuiTimers`
        // extension trait. Dropped at the end of this method,
        // restoring the previous value (typically null).
        let _scheduler_guard = crate::runtime::timers::SchedulerGuard::install(&self.scheduler);
        // RAW ENTRY trace — every event the input reader parsed lands
        // here. If trace shows clicks but no `Moved`, we know
        // motion events are NOT crossing this boundary — i.e.,
        // crossterm itself isn't producing them.
        crate::rdom_trace!("App::handle_event RAW: {event:?}");
        if let Some(r) = self.recorder.as_mut() {
            r.event(self.scheduler.borrow().now(), &event);
        }
        // Controls the app inserted since the last event get their text
        // node, and option lists it changed settle, before any default
        // action reads them.
        crate::runtime::derived_state::settle_controls(&mut self.dom);
        self.prelude.touched = true;
        match &event {
            CtEvent::Key(key) => {
                // A key may edit without moving the caret (Delete): the
                // caret blink restarts visible on every key, as in browsers.
                self.prelude.caret_blink.note_input();
                // Letting go of a key is not typing, nor is a modifier alone.
                let modifier = matches!(key.code, crossterm::event::KeyCode::Modifier(_));
                if !modifier && key.kind != crossterm::event::KeyEventKind::Release {
                    crate::runtime::navigation::steps::note_typing(&mut self.dom);
                }
                self.handle_key_event(*key)
            }
            CtEvent::Mouse(m) => {
                if matches!(m.kind, crossterm::event::MouseEventKind::Down(_)) {
                    self.prelude.caret_blink.note_input();
                }
                let (col, row) = (m.column, m.row);
                let focused_before = self.dom.focused();
                let outcome = self.router.route(&mut self.dom, event);
                crate::runtime::focus::visible::note_pointer_focus(&mut self.dom, focused_before);
                self.note_route(outcome);
                // CSS UI 4 §4.1: the pointer's shape over what it is on now.
                self.note_pointer(col, row);
                self.update_pointer_shape();
                // DRAG-AUTOSCROLL: (re)arm from the pointer's current position.
                self.note_autoscroll(col, row);
            }
            CtEvent::Resize(_, _) => {
                // `Terminal::autoresize` (called from `draw`) handles
                // buffer resizing + backend.clear() on the next paint.
                // Dispatch a `resize` event on the document root
                // (the "Window" target per HTML §UIEvents) so apps
                // can react to viewport changes before the paint.
                // Coalesced naturally — crossterm delivers one
                // Resize signal per terminal change, not per cell.
                // The last layout's area is stale: a geometry read in a
                // `resize` listener waits for the frame (`layout_flush`).
                crate::runtime::layout_flush::invalidate(&mut self.dom);
                let root = self.dom.root();
                // `resize`: bubbles, NOT cancelable per HTML.
                let mut tui = TuiEvent::new("resize");
                tui.event.cancelable = false;
                self.dom
                    .dispatch_tui_event(root, &mut tui)
                    .expect("the document root is never dropped, and `tui` is fresh");
                // The boxes depend on the size; the styles only when one
                // read the viewport or a query flips, which the frame
                // decides (`frame::style_and_layout`).
                self.redraw.note(Redraw::Layout);

                // Re-arm mouse tracking after the resize signal.
                // Terminals (and tmux in some configurations) reset
                // DEC private-mode state across viewport changes;
                // EnableMouseCapture is idempotent on conformant
                // terminals and recovers motion-event delivery
                // where it was lost. Only on the terminal this App
                // set up (`App::new`) or one that opted in
                // (`with_mouse_rearm`): an App built `with_backend`
                // entered no mode on stdout and writes nothing there
                // unless asked (ACID-FIX-16, C16G-MOUSE-REARM).
                if self.mouse_rearm {
                    let mut stdout = std::io::stdout();
                    if let Err(e) =
                        crate::render::backend_crossterm::enter_mouse_capture(&mut stdout)
                    {
                        crate::rdom_trace!("Resize: failed to re-arm mouse capture: {e}");
                    } else {
                        crate::rdom_trace!("Resize: re-armed mouse capture");
                    }
                }
            }
            CtEvent::FocusGained => {
                self.prelude.caret_blink.set_terminal_focused(true);
                crate::rdom_trace!(
                    "App::handle_event: FocusGained (capture={:?}, hovered={:?})",
                    self.dom.pointer_capture(),
                    self.dom.hovered()
                );
            }
            CtEvent::FocusLost => {
                self.prelude.caret_blink.set_terminal_focused(false);
                crate::rdom_trace!(
                    "App::handle_event: FocusLost (capture={:?}, hovered={:?})",
                    self.dom.pointer_capture(),
                    self.dom.hovered()
                );
            }
            CtEvent::Paste(text) => {
                self.prelude.caret_blink.note_input();
                crate::runtime::navigation::steps::note_typing(&mut self.dom);
                // Terminals send a carriage return for a line end.
                self.paste(&text.replace("\r\n", "\n").replace('\r', "\n"));
            }
        }
        self.checkpoint();
    }
}
