//! The `App`'s construction-time options: consuming `with_*` builders
//! chained after [`App::new`] or [`App::with_backend`] (the table of every
//! option and its defaults is in the [`app`](super) module doc,
//! C12G-APP-CONFIG).

use crate::runtime::navigation::steps;
use std::rc::Rc;
use std::time::Duration;

use super::{App, AppContext, ControlFlow};
use crate::render::backend::Backend;
use crate::runtime::selection::clipboard::Clipboard;
use crate::runtime::url_opener::UrlOpener;

impl<B: Backend> App<B> {
    /// Re-arm the mouse capture on stdout at every resize, as [`App::new`]
    /// does for the terminal it set up — some terminals and multiplexers
    /// drop the DEC mouse modes across a resize. For an app that sets up
    /// its own crossterm terminal on stdout (mouse capture included) and
    /// passes it to [`App::with_backend`], which writes nothing to stdout
    /// by default: its output is its backend's.
    pub fn with_mouse_rearm(mut self, rearm: bool) -> Self {
        self.mouse_rearm = rearm;
        self
    }

    /// Report a modifier pressed alone: `keydown` and `keyup` with the key
    /// `"Control"`, `"Shift"`, `"Alt"` or `"Meta"`, as browsers do — to show
    /// the shortcuts while Ctrl is held, say. `keyup` then comes for Enter,
    /// Tab and Backspace too. Off by default: the terminal then sends every
    /// key another way ("report all keys as escape codes").
    ///
    /// It takes a terminal with the kitty keyboard protocol (kitty, Ghostty,
    /// WezTerm, foot, iTerm2, Alacritty), not on Windows; elsewhere nothing
    /// changes. Never the only way to something: many terminals do not
    /// report it. For [`App::run`]; keys given to
    /// [`handle_event`](App::handle_event) are taken as they are.
    pub fn with_modifier_keys(mut self, report: bool) -> Self {
        self.modifier_keys = report;
        self
    }

    /// The frame rate while timers, `requestAnimationFrame`,
    /// transitions or animations run: `fps` frames a second, clamped to
    /// 1–120. Default 60 (a 16 ms frame budget). Pass `30` on slower
    /// terminals or to reduce CPU.
    pub fn with_animation_frame_rate(mut self, fps: u16) -> Self {
        let fps = fps.clamp(1, 120);
        self.animation_frame_ms = (1000 / fps as u32).max(1);
        self
    }

    /// Set the caret blink half-period: the caret of a focused editable
    /// is painted for `period`, then hidden for `period`, restarting
    /// visible on every caret move, edit, key or click. `None` (or a zero
    /// duration) keeps a steady caret. Browsers follow the OS setting and
    /// no CSS property controls it, so this is an App option.
    /// [`App::new`] blinks at
    /// [`DEFAULT_CARET_BLINK`](crate::runtime::caret_blink::DEFAULT_CARET_BLINK)
    /// (530 ms); [`App::with_backend`] starts steady, so paint snapshots
    /// do not depend on the clock. Blinking wakes the event loop only
    /// while an editable with a caret is focused and the terminal has
    /// focus.
    pub fn with_caret_blink(mut self, period: Option<Duration>) -> Self {
        self.prelude.caret_blink.set_period(period);
        self
    }

    /// Emit the SGR extensions `caps` lists — the underline styles and
    /// color, the overline (CSS Text Decoration 4) — overriding what the
    /// backend had: [`App::new`]'s guess from the environment
    /// ([`SgrCapabilities::from_env`](crate::SgrCapabilities::from_env)),
    /// a [`TestBackend`](crate::TestBackend)'s
    /// [`BASIC`](crate::SgrCapabilities::BASIC). Force `BASIC` for output
    /// that is logged or recorded, or give a terminal the detection does
    /// not know its extensions. The next frame is drawn whole.
    pub fn with_sgr_capabilities(mut self, caps: crate::SgrCapabilities) -> Self {
        self.terminal.backend_mut().set_sgr_capabilities(caps);
        self.terminal.queue_full_redraw();
        self
    }

    /// The SGR extensions the app's backend emits.
    pub fn sgr_capabilities(&self) -> crate::SgrCapabilities {
        self.terminal.backend().sgr_capabilities()
    }

    /// Show images as `support` says — real pixels or half blocks —
    /// overriding what the backend had: [`App::new`]'s guess from the
    /// environment ([`ImageSupport::from_env`](crate::ImageSupport::from_env)),
    /// a [`TestBackend`](crate::TestBackend)'s
    /// [`HalfBlocks`](crate::ImageSupport::HalfBlocks). The next frame is
    /// drawn whole.
    pub fn with_image_support(mut self, support: crate::ImageSupport) -> Self {
        self.terminal.backend_mut().set_image_support(support);
        self.terminal.queue_full_redraw();
        self
    }

    /// How the app's backend shows images.
    pub fn image_support(&self) -> crate::ImageSupport {
        self.terminal.backend().image_support()
    }

    /// Emit every color at `depth` — the nearest the terminal shows: the
    /// xterm 256-color palette, the 16 ANSI colors, or none — overriding
    /// what the backend had: [`App::new`]'s guess from the environment
    /// ([`ColorDepth::detect`](crate::ColorDepth::detect): `NO_COLOR`,
    /// `COLORTERM`, `TERM`), a [`TestBackend`](crate::TestBackend)'s
    /// [`TrueColor`](crate::ColorDepth::TrueColor). The media features
    /// `color`, `color-index` and `monochrome` follow it
    /// (C16G-COLOR-DEPTH). The next frame is drawn whole.
    pub fn with_color_depth(mut self, depth: crate::ColorDepth) -> Self {
        self.set_color_depth(depth);
        self
    }

    /// The color depth the app's backend emits at.
    pub fn color_depth(&self) -> crate::ColorDepth {
        self.terminal.backend().color_depth()
    }

    /// [`with_color_depth`](Self::with_color_depth) on a running app.
    pub fn set_color_depth(&mut self, depth: crate::ColorDepth) {
        self.terminal.backend_mut().set_color_depth(depth);
        self.terminal.queue_full_redraw();
        self.sync_color_depth();
    }

    /// Report the backend's color depth to the media queries, restyling
    /// when a query flips.
    pub(super) fn sync_color_depth(&mut self) {
        let depth = self.terminal.backend().color_depth();
        if crate::style::cascade::document_color_depth(&self.dom) == depth {
            return;
        }
        crate::style::cascade::set_document_color_depth(&mut self.dom, depth);
        let sheets = self.prelude.cascade_order(&self.stylesheets);
        if crate::style::cascade::must_restyle(&self.dom, &sheets, &self.prelude.registry, false) {
            self.redraw.note(super::redraw::Redraw::Cascade);
        }
    }

    /// Replace the clipboard backend. Useful for tests
    /// (`MemoryClipboard`) and for apps that want custom format
    /// or transport on `copy`.
    pub fn with_clipboard(mut self, clipboard: Box<dyn Clipboard>) -> Self {
        self.clipboard = clipboard;
        self
    }

    /// Replace the URL opener backend used by the `<a href>`
    /// click default action. Useful for tests (`MemoryUrlOpener`
    /// to avoid launching browsers) and for apps that want custom
    /// external-URL handling (e.g. an in-app preview for
    /// `https://` instead of shelling out).
    ///
    /// The App's `<a href>` listener is installed by the constructor and
    /// reads the opener through a shared cell, so the swap takes effect
    /// whenever this is called.
    pub fn with_url_opener(self, opener: Rc<dyn UrlOpener>) -> Self {
        *self.url_opener.borrow_mut() = opener;
        self
    }

    /// Drive the app's clock by [`advance`](Self::advance) alone, from
    /// construction: no frame syncs it to the wall clock, not even one
    /// drawn before the first `advance` (which otherwise switches to the
    /// virtual clock itself). For headless drivers that need every run of
    /// the same steps to be the same — capture sessions, simulations. A
    /// frame waits for the `<img src>`s it asked for, for the same reason.
    pub fn with_virtual_clock(mut self) -> Self {
        self.virtual_clock = true;
        self
    }

    /// The crossterm event-poll timeout / tick cadence. Default 50 ms.
    /// `Duration::ZERO` disables tick firing entirely (the loop blocks
    /// until a real event arrives). In [`advance`](Self::advance)'s
    /// virtual time the tick handler fires once per period.
    pub fn with_tick_rate(mut self, d: Duration) -> Self {
        self.tick_rate = d;
        self
    }

    /// The tick handler: a callback that fires each iteration where no
    /// crossterm event arrived within the tick rate
    /// ([`with_tick_rate`](Self::with_tick_rate)) — sooner while something
    /// animates or a picture loads. Replaces an earlier one.
    ///
    /// It is rarely the right place. A result from another thread, a channel
    /// or a request is not to be looked for here, late and again and again:
    /// it arrives by itself with [`TuiTimers::spawn`](crate::TuiTimers::spawn)
    /// or [`AppHandle::inject`](crate::AppHandle::inject). What changes with
    /// time has [`TuiTimers::set_interval`](crate::TuiTimers::set_interval),
    /// what changes with each frame
    /// [`TuiTimers::request_animation_frame`](crate::TuiTimers::request_animation_frame).
    ///
    /// Return `ControlFlow::Quit` to exit the loop.
    pub fn with_tick_handler<F>(mut self, f: F) -> Self
    where
        F: FnMut(&mut AppContext<'_>) -> ControlFlow + 'static,
    {
        self.on_tick = Some(Box::new(f));
        self
    }

    /// Record every event the App handles and every frame it draws to
    /// `recorder` (`runtime::record`), from now on — for a capture session
    /// to replay. **The recording holds every key typed, passwords
    /// included**: record only where the person running the app chose to
    /// (a flag of the app's own), and handle the log as a secret. A write
    /// that fails stops the recording; [`run`](App::run) returns it.
    /// Give the recorder last: its header holds the configuration as it is
    /// now.
    /// While it records, a frame waits for the `<img src>`s it asked for,
    /// as a replay does.
    pub fn with_recorder(mut self, mut recorder: crate::runtime::record::Recorder) -> Self {
        let now = self.scheduler.borrow().now();
        let area = self.terminal.buffer().area;
        recorder.begin(now, area.width, area.height, &self.recording_config());
        self.recorder = Some(recorder);
        self
    }

    /// The configuration a recording of this App holds and a replay must
    /// match: the caret blink (`caret`, its half-period in ms or `off`),
    /// the animation frame (`frame`, ms), the tick rate (`tick`, ms), the
    /// color scheme (`scheme`) and where the App was asked to start
    /// (`location`, [`with_location`](App::with_location)).
    pub fn recording_config(&self) -> Vec<(&'static str, String)> {
        let caret = self
            .prelude
            .caret_blink
            .period()
            .map_or_else(|| "off".to_string(), |p| p.as_millis().to_string());
        let scheme = match self.color_scheme() {
            crate::ColorScheme::Light => "light",
            _ => "dark",
        };
        vec![
            ("caret", caret),
            ("frame", self.animation_frame_ms.to_string()),
            ("tick", self.tick_rate.as_millis().to_string()),
            ("scheme", scheme.to_string()),
            ("location", steps::started_at(&self.dom).href()),
        ]
    }

    /// The recorder, if the App records (its [`error`] says why it
    /// stopped, if it did).
    ///
    /// [`error`]: crate::runtime::record::Recorder::error
    pub fn recorder(&self) -> Option<&crate::runtime::record::Recorder> {
        self.recorder.as_ref()
    }
}
