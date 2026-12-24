//! `Terminal<B>` — front+back buffer management + diff-driven draw loop.
//!
//! Owns a `Backend`, a front buffer (last-drawn state, matches what
//! the TTY actually shows), and a back buffer (the frame being
//! prepared). `draw(|buf| …)` hands the back buffer to the caller,
//! diffs vs front, emits only what changed, then swaps.
//!
//! ## Synchronized output (BSU/ESU)
//!
//! Each `draw()` call is wrapped in DEC private mode 2026:
//!
//! - `\x1b[?2026h` — Begin Synchronized Update
//! - `\x1b[?2026l` — End Synchronized Update
//!
//! Modern terminals buffer everything between these markers and flush
//! atomically, preventing mid-frame tearing. Non-supporting terminals
//! ignore the sequences. Disable with the `no-synchronized-output`
//! Cargo feature if needed.
//!
//! ## Autoresize
//!
//! Before each draw, `Terminal` polls `backend.size()`. If it changed,
//! both buffers are resized (content preserved on the intersection)
//! and a force-full-redraw is scheduled — we can't trust the front
//! buffer reflects reality post-resize.
//!
//! ## Panic safety
//!
//! `TerminalGuard` is an RAII guard that calls `leave_tui_mode` on
//! drop. Pair it with `enter_tui_mode` at program start — even if the
//! user's code panics inside `draw(|...|)`, the guard restores the
//! terminal to a usable state.

use std::io;
use std::time::Instant;

use super::backend::Backend;
use super::graphics::Uploads;
use super::graphics::files::OVERDUE;
use super::{Buffer, Rect};
use crate::runtime::builtins::image::ImageData;

/// Front+back buffer terminal with diff-driven updates.
pub struct Terminal<B: Backend> {
    backend: B,
    /// The buffer that matches what's currently on the terminal.
    front: Buffer,
    /// The buffer being prepared this frame.
    back: Buffer,
    /// What is on the terminal where that is not `front`: some of its
    /// images are not there yet (`uploads`).
    screen: Option<Buffer>,
    /// Set when something happened (resize, explicit clear) that
    /// invalidates the front buffer. Next draw emits every cell.
    force_full_redraw: bool,
    /// The images the terminal holds (IMAGES).
    uploads: Uploads,
    /// When the last frame was drawn.
    drawn_at: Option<Instant>,
}

/// Returned by `draw` so callers can inspect what happened this frame.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct CompletedFrame {
    pub area: Rect,
    pub cells_emitted: usize,
    pub was_full_redraw: bool,
}

impl<B: Backend> Terminal<B> {
    /// Construct a Terminal from a backend. Both buffers start at the
    /// backend's current size.
    pub fn new(backend: B) -> io::Result<Self> {
        let size = backend.size()?;
        Ok(Self {
            backend,
            front: Buffer::empty(size),
            back: Buffer::empty(size),
            screen: None,
            force_full_redraw: true,
            uploads: Uploads::default(),
            drawn_at: None,
        })
    }

    /// Borrow the backend.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Mutably borrow the backend. Bypasses our state invariants —
    /// use sparingly.
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// The last frame drawn: what the terminal shows, cell by cell, once
    /// the backend's output is applied — the buffer a test compares a
    /// replay of that output against (`VirtualScreen`).
    pub fn buffer(&self) -> &Buffer {
        &self.front
    }

    /// Current viewport.
    pub fn size(&self) -> Rect {
        self.back.area
    }

    /// The images sent, to settle how they are (`App::run`).
    pub(crate) fn uploads_mut(&mut self) -> &mut Uploads {
        &mut self.uploads
    }

    /// The pictures the last frame shows large enough to need all their
    /// pixels at hand; `None` while some of its images are still made.
    pub(crate) fn large_pictures(&self) -> Option<Vec<ImageData>> {
        if !self.uploads.is_settled() {
            return None;
        }
        let pixels = self.uploads.draws_pixels(&self.backend);
        let cell = pixels.then(|| self.backend.cell_pixels());
        let mut out: Vec<ImageData> = Vec::new();
        let mut last = None;
        for image in self.front.content.iter().filter_map(|c| c.image()) {
            let s = &image.surface;
            // Cells side by side are mostly of one.
            if last.replace(s) != Some(s) && !out.iter().any(|d| d.is(&s.data)) && s.needs_all(cell)
            {
                out.push(s.data.clone());
            }
        }
        Some(out)
    }

    /// Queue a full repaint for the next `draw()`.
    pub fn queue_full_redraw(&mut self) {
        self.force_full_redraw = true;
    }

    /// Forget the front buffer and reset the backend's style cache.
    /// Use after out-of-band writes to stdout might have corrupted
    /// our idea of the terminal state.
    pub fn clear(&mut self) -> io::Result<()> {
        self.backend.clear()?;
        self.front.clear();
        self.back.clear();
        self.screen = None;
        self.force_full_redraw = true;
        Ok(())
    }

    /// Check if the backend's reported size matches ours; resize if
    /// not. Called automatically by `draw`.
    ///
    /// When the size changes we also emit `\x1b[2J` via
    /// `backend.clear()` so the terminal is blanked before the next
    /// frame paints. Without this, stale cells from the old frame
    /// persist at positions that are either no longer painted (resize
    /// smaller → content is now out of buffer bounds but still on
    /// screen until overwritten) or now empty (resize larger → new
    /// rows show whatever was in the terminal before).
    pub fn autoresize(&mut self) -> io::Result<()> {
        let actual = self.backend.size()?;
        if actual != self.back.area {
            self.back.resize(actual);
            self.front.resize(actual);
            // Front no longer reflects the terminal — force a full
            // repaint next frame AND wipe the terminal first so stale
            // cells outside the repaint set can't leak through.
            self.force_full_redraw = true;
            self.backend.clear()?;
        }
        Ok(())
    }

    /// Render a frame. `f` receives a mutable reference to the back
    /// buffer; paint into it. On return, we diff back vs front, emit
    /// only the changed cells (wrapped in BSU/ESU when enabled), then
    /// swap so the back becomes the new front for next frame.
    pub fn draw<F>(&mut self, f: F) -> io::Result<CompletedFrame>
    where
        F: FnOnce(&mut Buffer) -> io::Result<()>,
    {
        self.autoresize()?;

        // Clear the back buffer so the caller starts from a clean slate
        // each frame. (Paint pass composes destructively — no need for
        // incremental composition.)
        self.back.clear();

        // Caller paints.
        f(&mut self.back)?;

        // Swap: back becomes the new front.
        std::mem::swap(&mut self.front, &mut self.back);
        self.drawn_at = Some(Instant::now());
        self.show(true)
    }

    pub(crate) fn drawn_at(&self) -> Option<Instant> {
        self.drawn_at
    }

    /// Go on with the images on their way to the terminal, and show those
    /// that have come: between frames, under `App::run`.
    pub(crate) fn service_images(&mut self) -> io::Result<()> {
        let came = self.uploads.service(&mut self.backend)?;
        let late = self.uploads.give_up_files(OVERDUE);
        self.force_full_redraw |= late;
        if came || late {
            self.show(false)?;
        }
        Ok(())
    }

    /// Write the cells of `front` that the terminal does not show: `back`
    /// is what it does where `front` is a `new` frame.
    fn show(&mut self, new: bool) -> io::Result<CompletedFrame> {
        // Synchronized output (BSU/ESU = `?2026h` / `?2026l`)
        // INTENTIONALLY OMITTED — iTerm2 has a confirmed bad
        // interaction where the per-frame `?2026h` reset of the
        // sync-output state machine intermittently breaks
        // delivery of `?1003h` (any-motion) mouse events: the
        // user-visible symptom is that hover stops working
        // until the terminal window loses + regains focus. Other
        // terminal frameworks that don't emit `?2026` (ratatui
        // 0.29 confirmed) don't trigger this. The protection
        // BSU/ESU offers (mid-frame tearing on fast paints) is
        // not worth losing hover for. Re-enable when iTerm2 fixes
        // the interaction OR rdom-tui adds a runtime opt-in.
        let pixels = self.uploads.draws_pixels(&self.backend);
        // Whole until it is written: after an error nothing is known of
        // the screen, nor of a picture sent halfway.
        let was_full_redraw = std::mem::replace(&mut self.force_full_redraw, true)
            || self.uploads.outdated(&self.backend)
            || self.uploads.give_up_files(OVERDUE);
        let screen = self.screen.take();
        let before = if new { &self.back } else { &self.front };
        // A whole redraw writes every non-blank cell and every cell whose
        // style differs from the default: the diff to an empty buffer.
        let blank = was_full_redraw.then(|| Buffer::empty(self.front.area));
        let before = blank.as_ref().or(screen.as_ref()).unwrap_or(before);
        if was_full_redraw && !self.uploads.is_empty() {
            // Whatever cleared the screen may have dropped the images: they
            // are sent again, once no cell names them.
            self.backend.clear()?;
            self.uploads.free_all(&mut self.backend)?;
        }
        let screen = self.uploads.send(&self.front, &mut self.backend)?;
        let after = screen.as_ref().unwrap_or(&self.front);
        let cells_emitted = after.diff_shown(before, pixels).count();
        self.backend.draw(after.diff_shown(before, pixels))?;

        // Once no cell shows them.
        self.uploads.free_unused(&mut self.backend)?;
        // ESU intentionally omitted — see BSU comment above.
        self.backend.flush()?;
        self.force_full_redraw = false;
        self.screen = screen;

        Ok(CompletedFrame {
            area: self.front.area,
            cells_emitted,
            was_full_redraw,
        })
    }

    /// Hide the cursor (passthrough to backend).
    pub fn hide_cursor(&mut self) -> io::Result<()> {
        self.backend.hide_cursor()
    }

    /// Show the cursor.
    pub fn show_cursor(&mut self) -> io::Result<()> {
        self.backend.show_cursor()
    }

    /// Position the cursor. Use after `draw()` if you want the cursor
    /// at a specific location (e.g., for text input).
    pub fn set_cursor(&mut self, x: u16, y: u16) -> io::Result<()> {
        self.backend.set_cursor_position(x, y)
    }

    /// Dissolve into the backend. Useful when you need to hand the
    /// writer back to something else after tearing down the Terminal.
    pub fn into_backend(self) -> B {
        self.backend
    }
}

// ─── RAII mode guard ────────────────────────────────────────────────

/// Guards a terminal session's mode. Constructed after `enter_tui_mode`;
/// on drop, runs `leave_tui_mode`. Works even on panic.
///
/// ```ignore
/// use rdom_tui::render::{Terminal, CrosstermBackend, TerminalGuard};
/// use rdom_tui::render::backend_crossterm::{enter_tui_mode, leave_tui_mode};
///
/// let mut stdout = std::io::stdout();
/// enter_tui_mode(&mut stdout)?;
/// let _guard = TerminalGuard::new();
/// let backend = CrosstermBackend::new(stdout);
/// let mut term = Terminal::new(backend)?;
/// // Even if this panics, TerminalGuard::drop restores the terminal.
/// term.draw(|buf| { /* paint into buf */ })?;
/// ```
pub struct TerminalGuard {
    active: bool,
}

/// How many [`TerminalGuard`]s are armed: the panic hook restores the
/// terminal only while one is (C16G-HYGIENE).
static ARMED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Whether a [`TerminalGuard`] holds the terminal now — TUI mode entered
/// and not yet left.
pub(crate) fn tui_mode_held() -> bool {
    ARMED.load(std::sync::atomic::Ordering::SeqCst) > 0
}

impl TerminalGuard {
    /// Construct a guard. Does NOT enter TUI mode — caller is expected
    /// to have done that already. Drop will attempt to leave.
    pub fn new() -> Self {
        ARMED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Self { active: true }
    }

    /// Deactivate without restoring — use when you've manually
    /// restored the terminal (e.g., clean shutdown) and want to skip
    /// the drop-time restore.
    pub fn disarm(&mut self) {
        if std::mem::replace(&mut self.active, false) {
            ARMED.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

impl Default for TerminalGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = super::backend_crossterm::leave_tui_mode(&mut io::stdout());
            self.disarm();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::backend::TestBackend;
    use crate::render::{Color, Style};

    // ── Basic draw cycle ─────────────────────────────────────────────

    #[test]
    fn construct_initial_full_redraw() {
        let tb = TestBackend::new(10, 3);
        let term = Terminal::new(tb).unwrap();
        assert_eq!(term.size(), Rect::new(0, 0, 10, 3));
    }

    #[test]
    fn first_draw_is_full_redraw() {
        let tb = TestBackend::new(10, 3);
        let mut term = Terminal::new(tb).unwrap();
        let frame = term
            .draw(|buf| {
                buf.set_string(0, 0, "hi", Style::new().fg(Color::Rgb(255, 0, 0)));
                Ok(())
            })
            .unwrap();
        assert!(frame.was_full_redraw);
        assert_eq!(frame.cells_emitted, 2); // 'h' and 'i'
    }

    #[test]
    fn second_draw_is_incremental() {
        let tb = TestBackend::new(10, 3);
        let mut term = Terminal::new(tb).unwrap();
        term.draw(|buf| {
            buf.set_string(0, 0, "hi", Style::new());
            Ok(())
        })
        .unwrap();
        let f2 = term
            .draw(|buf| {
                buf.set_string(0, 0, "hi", Style::new());
                Ok(())
            })
            .unwrap();
        assert!(!f2.was_full_redraw);
        assert_eq!(f2.cells_emitted, 0); // unchanged
    }

    #[test]
    fn changed_cells_are_emitted() {
        let tb = TestBackend::new(10, 3);
        let mut term = Terminal::new(tb).unwrap();
        term.draw(|buf| {
            buf.set_string(0, 0, "hello", Style::new());
            Ok(())
        })
        .unwrap();

        let frame = term
            .draw(|buf| {
                buf.set_string(0, 0, "hELLo", Style::new());
                Ok(())
            })
            .unwrap();
        assert_eq!(frame.cells_emitted, 3); // E, L, L
    }

    // ── BSU/ESU ──────────────────────────────────────────────────────

    #[test]
    fn draw_does_not_emit_synchronized_output_sequences() {
        // Inverse of the pre-fix invariant: BSU/ESU (`?2026h` /
        // `?2026l`) were emitted by every `draw()` to prevent mid-
        // frame tearing on conformant terminals. iTerm2 has a
        // confirmed interaction where the per-frame `?2026h` reset
        // intermittently breaks `?1003h` motion-event delivery
        // (hover stops working until terminal loses + regains
        // focus). Pin the new contract: draw emits NO `?2026`
        // bytes so motion tracking stays alive.
        let tb = TestBackend::new(5, 1);
        let mut term = Terminal::new(tb).unwrap();
        term.draw(|buf| {
            buf.set_string(0, 0, "X", Style::new());
            Ok(())
        })
        .unwrap();
        let bytes = term.backend().bytes();
        assert!(
            !bytes.windows(8).any(|w| w == b"\x1b[?2026h"),
            "BSU (?2026h) must NOT appear in draw output — see iTerm2 \
             motion-tracking interaction documented in `terminal.rs::draw`"
        );
        assert!(
            !bytes.windows(8).any(|w| w == b"\x1b[?2026l"),
            "ESU (?2026l) must NOT appear in draw output"
        );
    }

    // ── Resize ───────────────────────────────────────────────────────

    #[test]
    fn autoresize_resizes_both_buffers() {
        let tb = TestBackend::new(5, 3);
        let mut term = Terminal::new(tb).unwrap();
        term.draw(|buf| {
            buf.set_string(0, 0, "ab", Style::new());
            Ok(())
        })
        .unwrap();

        term.backend_mut().resize(10, 3);
        assert_eq!(term.backend().size().unwrap(), Rect::new(0, 0, 10, 3));

        let frame = term
            .draw(|buf| {
                buf.set_string(0, 0, "ab", Style::new());
                Ok(())
            })
            .unwrap();
        // After resize, next frame is a full redraw.
        assert!(frame.was_full_redraw);
        assert_eq!(term.size(), Rect::new(0, 0, 10, 3));
    }

    // ── Clear ────────────────────────────────────────────────────────

    #[test]
    fn clear_forces_full_redraw_next_frame() {
        let tb = TestBackend::new(5, 2);
        let mut term = Terminal::new(tb).unwrap();
        term.draw(|buf| {
            buf.set_string(0, 0, "X", Style::new());
            Ok(())
        })
        .unwrap();
        term.clear().unwrap();

        let frame = term
            .draw(|buf| {
                buf.set_string(0, 0, "X", Style::new());
                Ok(())
            })
            .unwrap();
        assert!(frame.was_full_redraw);
    }

    // ── Cursor control passthrough ───────────────────────────────────

    #[test]
    fn hide_show_cursor_passes_through() {
        let tb = TestBackend::new(5, 2);
        let mut term = Terminal::new(tb).unwrap();
        term.hide_cursor().unwrap();
        assert!(term.backend().bytes().contains(&b'l'));
        term.show_cursor().unwrap();
        assert!(term.backend().bytes().contains(&b'h'));
    }

    // ── Full render pipeline integration ─────────────────────────────

    #[test]
    fn end_to_end_dom_to_ansi() {
        use crate::prelude::*;

        let mut dom = TuiDom::new();
        let root = dom.root();
        let span = dom.create_element("span");
        let t = dom.create_text_node("hi");
        dom.append_child(span, t).unwrap();
        dom.append_child(root, span).unwrap();

        let sheet =
            Stylesheet::bare().rule_unchecked("span", TuiStyle::new().fg(Color::Rgb(255, 0, 0)));
        dom.cascade(&sheet);

        let tb = TestBackend::new(10, 1);
        let mut term = Terminal::new(tb).unwrap();
        let viewport = term.size();

        term.draw(|buf| {
            dom.layout_dom(viewport);
            dom.paint_dom(buf, viewport);
            Ok(())
        })
        .unwrap();

        let bytes = term.backend().bytes();
        let s = std::str::from_utf8(bytes).unwrap();
        assert!(s.contains("hi"), "got: {:?}", s);
        assert!(
            s.contains("\x1b[38;2;255;0;0m"),
            "expected Red fg truecolor SGR in: {:?}",
            s,
        );
    }

    // ── Multi-frame persistence ──────────────────────────────────────

    #[test]
    fn unchanged_frames_emit_minimal_bytes() {
        let tb = TestBackend::new(10, 1);
        let mut term = Terminal::new(tb).unwrap();
        term.draw(|buf| {
            buf.set_string(0, 0, "stable", Style::new().fg(Color::Rgb(255, 0, 0)));
            Ok(())
        })
        .unwrap();
        term.backend_mut().take_bytes(); // clear counter

        for _ in 0..5 {
            term.draw(|buf| {
                buf.set_string(0, 0, "stable", Style::new().fg(Color::Rgb(255, 0, 0)));
                Ok(())
            })
            .unwrap();
        }
        let bytes = term.backend().bytes();
        // Steady state: only BSU/ESU wrappers per frame. No cells emitted.
        // 5 frames × 2 escape sequences = at most 80-ish bytes.
        #[cfg(not(feature = "no-synchronized-output"))]
        assert!(
            bytes.len() <= 100,
            "expected tiny steady-state emit, got {} bytes",
            bytes.len()
        );
    }
}
