//! `CrosstermBackend` — real terminal I/O.
//!
//! Wraps any `Write` (typically `stdout()`) and uses crossterm for
//! platform-specific bits (raw mode enter/exit, alt screen, size
//! detection, Windows compatibility). SGR and cursor bytes are
//! emitted by us — crossterm is used as a thin OS-portability layer,
//! not as a styling system.
//!
//! We do NOT import crossterm's `Color` or `Attribute` types. Our
//! `Color` / `Modifier` and `sgr::emit_*` produce the same bytes
//! crossterm would emit via `SetForegroundColor(...)`.

use std::io::{self, Write};

#[cfg(unix)]
use crossterm::event::EnableBracketedPaste;
use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableFocusChange,
    EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::terminal;
use crossterm::{cursor, execute, queue};

use super::backend::{Backend, BackendState, Output, draw_iter};
use super::sgr::{SgrCapabilities, emit_cup};
use super::{Cell, ImageSupport, Rect};

pub struct CrosstermBackend<W: Write> {
    writer: W,
    state: BackendState,
    out: Output,
}

impl<W: Write> CrosstermBackend<W> {
    /// A backend writing to `writer`, for a terminal of
    /// [`SgrCapabilities::BASIC`] ([`Self::with_sgr_capabilities`]).
    pub fn new(writer: W) -> Self {
        Self {
            writer,
            state: BackendState::default(),
            out: Output {
                caps: SgrCapabilities::BASIC,
                depth: crate::ColorDepth::TrueColor,
                images: ImageSupport::HalfBlocks,
            },
        }
    }

    /// Emit the SGR extensions `caps` lists — the underline styles and
    /// color, the overline — as to a terminal that has them
    /// ([`SgrCapabilities::from_env`] guesses the running terminal's).
    pub fn with_sgr_capabilities(mut self, caps: SgrCapabilities) -> Self {
        self.out.caps = caps;
        self
    }

    /// Emit every color at `depth`, the nearest the terminal shows
    /// (initially [`TrueColor`](crate::ColorDepth::TrueColor);
    /// [`ColorDepth::detect`](crate::ColorDepth::detect) reads the
    /// running terminal's).
    pub fn with_color_depth(mut self, depth: crate::ColorDepth) -> Self {
        self.out.depth = depth;
        self
    }

    /// Show images as `support` says, initially as half blocks
    /// ([`ImageSupport::from_env`] guesses the running terminal's).
    pub fn with_image_support(mut self, support: ImageSupport) -> Self {
        self.out.images = support;
        self
    }

    /// Borrow the underlying writer.
    pub fn writer(&self) -> &W {
        &self.writer
    }

    /// Mutably borrow the underlying writer. Use sparingly — writes
    /// made through it bypass our state cache.
    pub fn writer_mut(&mut self) -> &mut W {
        &mut self.writer
    }
}

impl<W: Write> Write for CrosstermBackend<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writer.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

impl<W: Write> Backend for CrosstermBackend<W> {
    fn size(&self) -> io::Result<Rect> {
        let (w, h) = terminal::size()?;
        Ok(Rect::new(0, 0, w, h))
    }

    fn clear(&mut self) -> io::Result<()> {
        execute!(
            self.writer,
            terminal::Clear(terminal::ClearType::All),
            cursor::MoveTo(0, 0),
        )?;
        // Follow with our own SGR reset so state matches terminal.
        self.writer.write_all(b"\x1b[0m")?;
        self.state = BackendState::default();
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        execute!(self.writer, cursor::Hide)
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        execute!(self.writer, cursor::Show)
    }

    fn set_cursor_position(&mut self, x: u16, y: u16) -> io::Result<()> {
        emit_cup(&mut self.writer, x, y)?;
        self.state.cursor = Some((x, y));
        Ok(())
    }

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        draw_iter(&mut self.writer, &mut self.state, self.out, content)
    }

    fn reset_style_cache(&mut self) {
        self.state = BackendState::default();
    }

    fn set_sgr_capabilities(&mut self, caps: SgrCapabilities) {
        self.out.caps = caps;
    }

    fn sgr_capabilities(&self) -> SgrCapabilities {
        self.out.caps
    }

    fn set_color_depth(&mut self, depth: crate::ColorDepth) {
        self.out.depth = depth;
    }

    fn color_depth(&self) -> crate::ColorDepth {
        self.out.depth
    }

    fn set_image_support(&mut self, support: ImageSupport) {
        self.out.images = support;
    }

    fn image_support(&self) -> ImageSupport {
        self.out.images
    }

    fn cell_pixels(&self) -> (u16, u16) {
        // `TIOCGWINSZ`: 0 where the terminal does not say, an error on
        // Windows.
        match terminal::window_size() {
            Ok(s) if s.columns > 0 && s.rows > 0 && s.width >= s.columns && s.height >= s.rows => {
                (s.width / s.columns, s.height / s.rows)
            }
            _ => (8, 16),
        }
    }
}

// ─── Mode management (raw mode, alt screen) ─────────────────────────

/// Enable the standard "TUI app" mode: raw input, alternate screen,
/// cursor hidden, **mouse capture enabled**, pastes marked as such
/// (bracketed paste, on Unix: a loop of your own hands
/// `Event::Paste` to `App::handle_event`, as it does keys). Restored by
/// `leave_tui_mode` or the `TerminalGuard` (see `terminal.rs`) on
/// drop.
///
/// Mouse capture is on by default for rdom-tui apps — the runtime
/// routes mouse events (click, hover, wheel) through the DOM just
/// like a browser. An app that wants the terminal emulator's own
/// drag-to-select behavior (e.g., read-only viewers) can call
/// [`leave_mouse_capture`] + [`enter_mouse_capture`] around a
/// specific region — or opt out at startup with the
/// `no-mouse-capture` cargo feature on `rdom-tui`.
pub fn enter_tui_mode<W: Write>(writer: &mut W) -> io::Result<()> {
    // Single batched execute! — the ratatui-canonical pattern
    // that's known to work reliably on iTerm2 and other
    // terminals. Earlier in this codebase we
    // tried splitting the writes per-sequence + various
    // pre-resets / focus-cycle kicks chasing a hover bug; none of
    // those helped, because the actual root cause was elsewhere
    // (Terminal::draw was emitting BSU/ESU `?2026` on every
    // frame, which interacted badly with iTerm2 motion tracking).
    // With BSU/ESU removed (see `terminal.rs::draw`), this clean
    // setup is sufficient.
    //
    // Ordering: the escape write happens BEFORE raw mode is enabled.
    // If the write fails (closed tty, EPIPE) nothing has changed yet
    // and the error simply propagates; the old order enabled raw mode
    // first and a failed write left the user's shell raw with no
    // guard constructed to undo it (HARDENING-2026-09 R11).
    enter_modes(writer)?;
    if let Err(e) = terminal::enable_raw_mode() {
        // Raw mode failed after the screen was switched: best-effort
        // undo of the escapes so the caller gets back a normal
        // screen. We are already returning `e`; a second failure
        // here has nowhere better to go.
        let _ = execute!(
            writer,
            PopKeyboardEnhancementFlags,
            DisableBracketedPaste,
            DisableFocusChange,
            DisableMouseCapture,
            cursor::Show,
            terminal::LeaveAlternateScreen,
        );
        return Err(e);
    }
    Ok(())
}

/// The escapes of [`enter_tui_mode`]: all of it but raw mode.
fn enter_modes<W: Write>(writer: &mut W) -> io::Result<()> {
    execute!(
        writer,
        terminal::EnterAlternateScreen,
        cursor::Hide,
        EnableMouseCapture,
        EnableFocusChange,
    )?;
    // What the terminal pastes comes marked as a paste. Not on Windows,
    // where the console reader would deliver the marks as typed keys.
    #[cfg(unix)]
    execute!(writer, EnableBracketedPaste)?;
    // The kitty keyboard protocol is a progressive enhancement: a terminal
    // API without it (the legacy Windows console) has nothing to push.
    unless_unsupported(execute!(
        writer,
        PushKeyboardEnhancementFlags(
            KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                | KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES,
        ),
    ))
}

/// Restore the terminal to its pre-`enter_tui_mode` state: pop the
/// keyboard enhancement flags, disable focus reports, mouse capture and
/// bracketed paste, show the cursor, leave the alternate screen, stop
/// theme-change reports (Unix: DEC mode 2031, which `App::run` enables),
/// reset SGR, disable raw mode. Every step is attempted even when an
/// earlier one fails — a half-restored terminal is worse than an error
/// — and the first error is returned. Safe to call from a drop handler
/// — all crossterm operations map to idempotent-enough ANSI sequences.
pub fn leave_tui_mode<W: Write>(writer: &mut W) -> io::Result<()> {
    restore_terminal(writer, terminal::disable_raw_mode)
}

/// [`leave_tui_mode`]'s steps, with the raw-mode switch passed in (a
/// test cannot leave raw mode it never entered).
pub(crate) fn restore_terminal<W: Write>(
    writer: &mut W,
    raw_off: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let mut first = Ok(());
    let mut step = |result: io::Result<()>| {
        if first.is_ok() {
            first = result;
        }
    };
    // The keyboard flags first: kitty keeps one stack per screen, and
    // the flags were pushed on the alternate one.
    step(unless_unsupported(queue!(
        writer,
        PopKeyboardEnhancementFlags
    )));
    step(queue!(writer, DisableFocusChange));
    step(queue!(writer, DisableMouseCapture));
    step(queue!(writer, DisableBracketedPaste));
    step(queue!(writer, cursor::Show));
    // The pointer shape an app sent (CSS UI 4 `cursor`, OSC 22).
    if let Some(reset) = crate::runtime::pointer_shape::restore_bytes() {
        step(writer.write_all(reset));
    }
    // The images still in the terminal: they are the alternate screen's.
    step(writer.write_all(&super::graphics::restore_bytes()));
    step(queue!(writer, terminal::LeaveAlternateScreen));
    #[cfg(unix)]
    step(writer.write_all(THEME_REPORTS_OFF));
    step(writer.write_all(b"\x1b[0m"));
    step(writer.flush());
    // Those the terminal has not read: it asks for no reply, so it says
    // nothing of one it misses.
    super::graphics::files::FILES.remove_all();
    step(raw_off());
    first
}

/// `result`, with an [`io::ErrorKind::Unsupported`] error taken as done: a
/// command for an optional protocol the terminal API does not have
/// (crossterm's keyboard enhancement flags on the legacy Windows console)
/// changed nothing that needs undoing. Every other error stands.
fn unless_unsupported(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if e.kind() == io::ErrorKind::Unsupported => Ok(()),
        other => other,
    }
}

/// DECSET 2031: report color-scheme changes (`CSI ? 997 ; 1|2 n`).
#[cfg(unix)]
const THEME_REPORTS_ON: &[u8] = b"\x1b[?2031h";
/// DECRST 2031.
#[cfg(unix)]
const THEME_REPORTS_OFF: &[u8] = b"\x1b[?2031l";

/// Ask the terminal to report color-scheme changes (DEC mode 2031,
/// `CSI ? 2031 h`; a terminal without it ignores the request).
/// `App::run` does, on Unix, where rdom's own input reader parses the
/// reports; crossterm 0.28's reader cannot (it holds every byte after
/// one), so a program reading input through crossterm must not enable
/// it. [`leave_tui_mode`] — run by the `TerminalGuard` and the panic
/// hook too — resets it.
#[cfg(unix)]
pub(crate) fn enter_theme_reports<W: Write>(writer: &mut W) -> io::Result<()> {
    writer.write_all(THEME_REPORTS_ON)?;
    writer.flush()
}

/// Ask a terminal with the kitty keyboard protocol for every key, a
/// modifier alone included, and for the text each types: "report all keys
/// as escape codes" (8), "report associated text" (16) and "report
/// alternate keys" (4: what Shift makes of the key), added to the
/// flags [`enter_tui_mode`] pushed (mode 2). [`leave_tui_mode`] pops them
/// all. For rdom's own reader, like [`enter_theme_reports`]: crossterm
/// 0.28's does not know the text.
#[cfg(unix)]
pub(crate) fn enter_all_keys<W: Write>(writer: &mut W) -> io::Result<()> {
    writer.write_all(b"\x1b[=28;2u")?;
    writer.flush()
}

/// Explicitly enable mouse capture after `enter_tui_mode` has already
/// run (e.g., re-enable after a temporary `leave_mouse_capture`).
/// Idempotent at the terminal level — sending the sequence twice is
/// harmless.
pub fn enter_mouse_capture<W: Write>(writer: &mut W) -> io::Result<()> {
    execute!(writer, EnableMouseCapture)
}

/// Temporarily disable mouse capture without leaving TUI mode — the
/// terminal emulator gets mouse events back, so the user can use its
/// native drag-to-select / right-click-menu. Pair with
/// [`enter_mouse_capture`] to re-enable.
pub fn leave_mouse_capture<W: Write>(writer: &mut W) -> io::Result<()> {
    execute!(writer, DisableMouseCapture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{Color, Style};

    // We can test CrosstermBackend's byte output by pointing it at a
    // Vec<u8> instead of stdout. Mode / size operations require a real
    // terminal and are NOT tested here — covered by manual smoke tests.

    struct Sink(Vec<u8>);
    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn backend() -> CrosstermBackend<Sink> {
        CrosstermBackend::new(Sink(Vec::new()))
    }

    fn bytes(b: &CrosstermBackend<Sink>) -> &[u8] {
        &b.writer.0
    }

    /// HARDENING-2026-09 R11: `enter_tui_mode` must not leave the terminal
    /// in raw mode when the batched escape write fails. The write happens
    /// *before* raw mode is enabled, so a failing writer returns the
    /// writer's own error and raw mode was never touched. (In a non-tty
    /// test environment the old order failed on `enable_raw_mode` first,
    /// so this also pins the ordering.)
    #[test]
    fn enter_tui_mode_writes_escapes_before_enabling_raw_mode() {
        struct FailWriter;
        impl Write for FailWriter {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "closed tty"))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let err = enter_tui_mode(&mut FailWriter).expect_err("writer failure surfaces");
        assert_eq!(
            err.kind(),
            io::ErrorKind::BrokenPipe,
            "the writer's error, not raw-mode's: {err}"
        );
    }

    /// The terminal is asked to say what is a paste (DEC mode 2004) where
    /// rdom reads the reply; without it a paste comes as typed keys.
    #[test]
    fn a_paste_is_asked_for_as_one() {
        let mut on = Sink(Vec::new());
        enter_modes(&mut on).unwrap();
        let bytes = String::from_utf8_lossy(&on.0);
        assert_eq!(bytes.contains("\x1b[?2004h"), cfg!(unix), "{bytes:?}");
    }

    /// DEC mode 2031 (theme-change reports): `enter_theme_reports` sets
    /// it, and `leave_tui_mode` — which the guard and the panic hook run —
    /// resets it, so a terminal left behind does not send reports to the
    /// shell.
    #[cfg(unix)]
    #[test]
    fn theme_reports_are_entered_and_left() {
        let mut on = Sink(Vec::new());
        enter_theme_reports(&mut on).unwrap();
        assert_eq!(on.0, b"\x1b[?2031h");
        let mut off = Sink(Vec::new());
        // Raw mode was never entered here: disabling it is a no-op.
        leave_tui_mode(&mut off).unwrap();
        let bytes = String::from_utf8_lossy(&off.0);
        assert!(bytes.contains("\x1b[?2031l"), "{bytes:?}");
    }

    /// The flags are added to the ones pushed, so popping those leaves
    /// none to the shell.
    #[cfg(unix)]
    #[test]
    fn all_keys_are_asked_for_on_top_of_the_pushed_flags() {
        let mut on = Sink(Vec::new());
        enter_all_keys(&mut on).unwrap();
        assert_eq!(on.0, b"\x1b[=28;2u");
    }

    /// A writer whose first `fail` writes fail (a tty that hiccups, or is
    /// gone); later writes are kept.
    struct FailFirst {
        fail: usize,
        kept: Vec<u8>,
    }
    impl Write for FailFirst {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.fail > 0 {
                self.fail -= 1;
                return Err(io::Error::other("first failure"));
            }
            self.kept.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// `C4G-LEAVE-TUI`: one failed write does not skip the rest of the
    /// restore — the alternate screen is left, the cursor shown, the
    /// modes reset — and the first error is the one returned.
    #[test]
    fn leave_tui_mode_attempts_every_step_after_a_failed_write() {
        let mut w = FailFirst {
            fail: 1,
            kept: Vec::new(),
        };
        let err = leave_tui_mode(&mut w).expect_err("the failure surfaces");
        assert_eq!(err.to_string(), "first failure");
        let bytes = String::from_utf8_lossy(&w.kept);
        for step in ["\x1b[?2004l", "\x1b[?25h", "\x1b[?1049l", "\x1b[0m"] {
            assert!(bytes.contains(step), "{step:?} missing from {bytes:?}");
        }
        // Mouse capture is an escape sequence on Unix, a console-API call
        // on Windows.
        #[cfg(unix)]
        assert!(bytes.contains("\x1b[?1000l"), "{bytes:?}");
        #[cfg(unix)]
        assert!(bytes.contains("\x1b[?2031l"), "{bytes:?}");
    }

    /// A command the terminal API does not support (the keyboard
    /// enhancement flags on the legacy Windows console) is no failure; any
    /// other error is.
    #[test]
    fn an_unsupported_optional_command_is_no_failure() {
        let unsupported = io::Error::new(io::ErrorKind::Unsupported, "legacy console");
        assert!(unless_unsupported(Err(unsupported)).is_ok());
        let other = unless_unsupported(Err(io::Error::other("broken pipe")));
        assert_eq!(other.unwrap_err().to_string(), "broken pipe");
    }

    /// Raw mode is turned off even when every write fails.
    #[test]
    fn restore_turns_raw_mode_off_when_every_write_fails() {
        let mut w = FailFirst {
            fail: usize::MAX,
            kept: Vec::new(),
        };
        let mut raw_off = 0;
        let err = restore_terminal(&mut w, || {
            raw_off += 1;
            Ok(())
        })
        .expect_err("the failure surfaces");
        assert_eq!(err.to_string(), "first failure");
        assert_eq!(raw_off, 1);
    }

    #[test]
    fn set_cursor_position_emits_cup() {
        let mut b = backend();
        b.set_cursor_position(5, 2).unwrap();
        assert_eq!(bytes(&b), b"\x1b[3;6H");
    }

    #[test]
    fn draw_basic_cell() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 2));
        let mut next = prev.clone();
        next.set_string(2, 0, "hi", Style::new().fg(Color::Rgb(255, 0, 0)));

        let mut b = backend();
        b.draw(next.diff_iter(&prev)).unwrap();
        assert_eq!(bytes(&b), b"\x1b[1;3H\x1b[38;2;255;0;0mhi");
    }

    #[test]
    fn draw_persists_state_across_calls() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 2));
        let mut n1 = prev.clone();
        n1.set_string(0, 0, "A", Style::new().fg(Color::Rgb(255, 0, 0)));

        let mut b = backend();
        b.draw(n1.diff_iter(&prev)).unwrap();
        let snapshot_len = b.writer.0.len();

        // Next frame: same style, adjacent position → no CUP, no SGR.
        let mut n2 = prev.clone();
        n2.set_string(1, 0, "B", Style::new().fg(Color::Rgb(255, 0, 0)));
        b.draw(n2.diff_iter(&prev)).unwrap();
        let delta = &b.writer.0[snapshot_len..];
        assert_eq!(delta, b"B");
    }

    #[test]
    fn reset_style_cache_drops_history() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 2));
        let mut n1 = prev.clone();
        n1.set_string(0, 0, "A", Style::new().fg(Color::Rgb(255, 0, 0)));

        let mut b = backend();
        b.draw(n1.diff_iter(&prev)).unwrap();
        b.writer.0.clear();
        b.reset_style_cache();

        // Second frame re-emits CUP + SGR (we lost cache).
        let mut n2 = prev.clone();
        n2.set_string(0, 0, "B", Style::new().fg(Color::Rgb(255, 0, 0)));
        b.draw(n2.diff_iter(&prev)).unwrap();
        assert_eq!(bytes(&b), b"\x1b[1;1H\x1b[38;2;255;0;0mB");
    }

    // ── Polish #9: OSC 8 hyperlink emission ──────────────────────

    #[test]
    fn link_cells_emit_osc8_wrappers() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut next = prev.clone();
        next.set_string(0, 0, "hi", Style::new());
        next.set_link_range(0, 0, 2, Some("https://example.com"));

        let mut b = backend();
        b.draw(next.diff_iter(&prev)).unwrap();
        let out = bytes(&b);
        // Open sequence precedes the content; close sequence
        // follows the end of the draw.
        let expected = b"\x1b[1;1H\x1b]8;;https://example.com\x1b\\hi\x1b]8;;\x1b\\";
        assert_eq!(out, expected, "got {:?}", std::str::from_utf8(out));
    }

    #[test]
    fn adjacent_same_link_run_emits_one_open_and_one_close() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut next = prev.clone();
        next.set_string(0, 0, "abc", Style::new());
        next.set_link_range(0, 0, 3, Some("x"));

        let mut b = backend();
        b.draw(next.diff_iter(&prev)).unwrap();
        let out = String::from_utf8_lossy(bytes(&b)).to_string();
        // Exactly one open + one close despite three cells sharing
        // the link.
        assert_eq!(out.matches("\x1b]8;;x\x1b\\").count(), 1);
        assert_eq!(out.matches("\x1b]8;;\x1b\\").count(), 1);
    }

    #[test]
    fn link_transition_closes_old_opens_new() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut next = prev.clone();
        next.set_string(0, 0, "ab", Style::new());
        next.set_link_range(0, 0, 1, Some("first"));
        next.set_link_range(1, 0, 1, Some("second"));

        let mut b = backend();
        b.draw(next.diff_iter(&prev)).unwrap();
        let out = String::from_utf8_lossy(bytes(&b)).to_string();
        // Open first → 'a' → close+open second → 'b' → trailing close.
        assert!(out.contains("\x1b]8;;first\x1b\\a\x1b]8;;\x1b\\\x1b]8;;second\x1b\\b"));
        // Exactly two opens, two closes.
        assert_eq!(out.matches("\x1b]8;;first\x1b\\").count(), 1);
        assert_eq!(out.matches("\x1b]8;;second\x1b\\").count(), 1);
        assert_eq!(out.matches("\x1b]8;;\x1b\\").count(), 2); // close-first + final-close
    }

    #[test]
    fn draw_without_any_links_emits_no_osc8() {
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut next = prev.clone();
        next.set_string(0, 0, "plain", Style::new());

        let mut b = backend();
        b.draw(next.diff_iter(&prev)).unwrap();
        let out = String::from_utf8_lossy(bytes(&b)).to_string();
        assert!(!out.contains("\x1b]8;;"));
    }

    #[test]
    fn draw_closes_open_link_at_end_of_frame() {
        // A frame that ends mid-link should close before the draw
        // returns, so subsequent output by other code isn't
        // mistakenly wrapped.
        use crate::render::Buffer;
        let prev = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut next = prev.clone();
        next.set_string(0, 0, "x", Style::new());
        next.set_link_range(0, 0, 1, Some("u"));

        let mut b = backend();
        b.draw(next.diff_iter(&prev)).unwrap();
        let out = bytes(&b);
        assert!(out.ends_with(b"\x1b]8;;\x1b\\"));
    }

    /// An `href` is data from anywhere. A control character in it ends the
    /// OSC 8 string early, and what follows would be the terminal's to
    /// obey. The OSC 8 specification allows bytes 32–126 only; the rest is
    /// percent-encoded, tabs and newlines dropped, as the URL parser does
    /// (URL Standard §4.4).
    #[test]
    fn a_link_cannot_carry_control_characters_to_the_terminal() {
        use crate::render::Buffer;
        for (href, sent) in [
            (
                "https://x/\x1b\\\x1b]52;c;cHduZWQ=\x07",
                "https://x/%1B\\%1B]52;c;cHduZWQ=%07",
            ),
            ("https://x/\x1b[2J", "https://x/%1B[2J"),
            ("https://x/a\tb\r\nc", "https://x/abc"),
            ("https://x/\u{9c}\u{7f}", "https://x/%C2%9C%7F"),
            ("https://x/é", "https://x/%C3%A9"),
            ("https://x/%20?a=b#c d", "https://x/%20?a=b#c d"),
        ] {
            let prev = Buffer::empty(Rect::new(0, 0, 4, 1));
            let mut next = prev.clone();
            next.set_string(0, 0, "hi", Style::new());
            next.set_link_range(0, 0, 2, Some(href));
            let mut b = backend();
            b.draw(next.diff_iter(&prev)).unwrap();
            let expected = format!("\x1b[1;1H\x1b]8;;{sent}\x1b\\hi\x1b]8;;\x1b\\");
            assert_eq!(String::from_utf8_lossy(bytes(&b)), expected, "{href:?}");
        }
    }

    /// `set_symbol` and `Cell::new` store what a caller (a `<canvas>`'s
    /// paint callback, say) gives them. A symbol with a control character
    /// in it is drawn as a blank: the cell still takes its column.
    #[test]
    fn a_symbol_with_a_control_character_is_a_blank() {
        use crate::render::Buffer;
        for symbol in ["\x1b[2J", "\n", "\t", "a\x1b]0;t\x07", "\u{9b}2J"] {
            let mut prev = Buffer::empty(Rect::new(0, 0, 4, 1));
            prev.set_string(0, 0, "x", Style::new());
            let mut next = prev.clone();
            next.set_symbol(0, 0, symbol, Style::new());
            assert!(next.cell(0, 0).unwrap().is_blank(), "{symbol:?}");
            assert!(crate::render::Cell::new(symbol).is_blank(), "{symbol:?}");
            next.set_symbol(1, 0, "b", Style::new());
            let mut b = backend();
            b.draw(next.diff_iter(&prev)).unwrap();
            assert_eq!(bytes(&b), b"\x1b[1;1H b", "{symbol:?}");
        }
    }
}
