//! Keyboard defaults of an [`App`]: the `keydown` / `keyup` pipeline
//! ([`App::handle_key_event`]) and the runtime-owned default actions it
//! routes a key through — clipboard copy / cut / paste, undo / redo,
//! editable-key defaults (movement, Enter, character insert), selection
//! and scroll keys, focus navigation, and the Ctrl-C exit.

use super::redraw::Redraw;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::App;
use crate::render::backend::Backend;
use crate::{TuiDom, TuiEvent};

impl<B: Backend> App<B> {
    /// Fire `beforeunload` (HTML §7.4.2) at the root, which stands for the
    /// window: whether the person may leave. `prevent_default()` holds
    /// them; asking is the app's.
    fn may_unload(&mut self) -> bool {
        let root = self.dom.root();
        let mut tui = TuiEvent::new("beforeunload");
        tui.event.bubbles = false;
        crate::tui_event::dispatch_to_live(&mut self.dom, root, &mut tui);
        self.redraw
            .note_if(tui.event.redraw_requested(), Redraw::Cascade);
        !tui.event.default_prevented()
    }

    /// Process one crossterm key event: `keyup` on release, otherwise
    /// the clipboard intercept, the Ctrl-C exit, `keydown` dispatch to
    /// the focused element (or root), Shift+F10 `contextmenu`, and the
    /// default actions when the handler did not prevent them. Called by
    /// [`App::handle_event`] with the scheduler guard already installed.
    pub(super) fn handle_key_event(&mut self, key: KeyEvent) {
        use crossterm::event::KeyEventKind;
        // Keyboard use makes the focus evident (`:focus-visible`) —
        // before dispatch, so listeners and a Tab move see it.
        crate::runtime::focus::visible::note_key(&mut self.dom, key);
        // Release events fire `keyup` to the focused
        // element only — no clipboard handling, no Ctrl-C
        // exit (terminals don't reliably report the
        // release event for those anyway), no default
        // actions. Pairs with `keydown` for symmetry.
        if key.kind == KeyEventKind::Release {
            let target = self.dom.focused().unwrap_or_else(|| self.dom.root());
            let mut tui = TuiEvent::keyup(key);
            crate::tui_event::dispatch_to_live(&mut self.dom, target, &mut tui);
            self.redraw
                .note_if(tui.event.redraw_requested(), Redraw::Cascade);
            return;
        }

        // Clipboard shortcuts intercept the key before it's
        // dispatched as a normal `keydown`. A non-collapsed
        // selection turns Ctrl-C into "copy" instead of
        // "quit" — matches how terminals + browsers behave.
        if try_handle_clipboard_key(self, key) {
            return;
        }

        // Ctrl-C: universal exit. It is no `keydown`, so an app that
        // takes every key can still be left; one that has something to
        // lose listens for `beforeunload`.
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            // Held down it is one Ctrl-C: its repeats answer no question
            // the first asked.
            if key.kind != KeyEventKind::Repeat {
                self.should_quit |= self.may_unload();
            }
            return;
        }

        // Dispatch `keydown` to the focused element (or root).
        // Both `Press` and `Repeat` flow through this path;
        // browsers don't distinguish auto-repeat keydown from
        // initial keydown either (the DOM `KeyboardEvent.repeat`
        // bit is on the detail, set by `key_translate`).
        let target = self.dom.focused().unwrap_or_else(|| self.dom.root());
        let mut tui = TuiEvent::keydown(key);
        crate::tui_event::dispatch_to_live(&mut self.dom, target, &mut tui);

        // Shift+F10 → contextmenu on the focused element
        // (accessibility / keyboard-only equivalent of
        // right-click). Dispatched as a fresh event after
        // keydown so a handler that wants to suppress the
        // keydown path doesn't accidentally swallow the
        // contextmenu intent. Synthesized; no mouse
        // coordinates (button=Left sentinel, buttons=0).
        if key.code == KeyCode::F(10) && key.modifiers.contains(KeyModifiers::SHIFT) {
            let mut cm = TuiEvent::new("contextmenu");
            cm.event = cm.event.clone().with_synthetic(true);
            crate::tui_event::dispatch_to_live(&mut self.dom, target, &mut cm);
            self.redraw
                .note_if(cm.event.redraw_requested(), Redraw::Cascade);
        }

        // Default actions — only run if the handler didn't
        // call prevent_default. Selection-keyboard defaults
        // (Ctrl-A, Shift+arrows) run first so a selection
        // extend doesn't get overridden by focus nav.
        if !tui.event.default_prevented() {
            if crate::runtime::selection::keyboard::try_handle_key(&mut self.dom, key)
                || try_handle_editable_key(&mut self.dom, key)
            {
                // Their restyles (focus, text, attributes) are tracker
                // roots; the selection and the text feed layout.
                self.redraw.note(Redraw::Layout);
            } else if try_handle_navigation_key(&mut self.dom, key) {
                self.redraw.note(Redraw::Layout);
            } else if crate::runtime::scrollbar::handle_scroll_key(&mut self.dom, key) {
                // A scroll key moves scroll offsets only: the scrolled
                // boxes move, nothing is laid out.
                self.redraw.note(Redraw::Scroll);
            } else {
                match key.code {
                    KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => {
                        crate::runtime::focus::tabindex::focus_prev(&mut self.dom);
                        self.redraw.note(Redraw::Layout);
                    }
                    KeyCode::Tab => {
                        crate::runtime::focus::tabindex::focus_next(&mut self.dom);
                        self.redraw.note(Redraw::Layout);
                    }
                    KeyCode::BackTab => {
                        // Some terminals report Shift+Tab as BackTab.
                        crate::runtime::focus::tabindex::focus_prev(&mut self.dom);
                        self.redraw.note(Redraw::Layout);
                    }
                    _ => {}
                }
            }
        }

        // Listener-requested repaint (state outside the DOM the
        // tracker can't see — e.g. a canvas reading app state).
        self.redraw
            .note_if(tui.event.redraw_requested(), Redraw::Cascade);
        // What the listeners changed through the DOM — restyles, text,
        // selection — the dirty tracker recorded; the next frame reads
        // it (frame prelude stage 9, `P7G-OFF-EVENT-PAINT-1`).
    }

    /// Paste `text`: the `paste` event at the focused element (or the
    /// root), then its default action, which puts the text in the place of
    /// the selection in an editable; elsewhere there is none, and the event
    /// is the app's (to open a pasted URL, say). For Ctrl-V, with the
    /// clipboard's text, and for what the terminal pastes.
    pub(super) fn paste(&mut self, text: &str) {
        let target = self.dom.focused().unwrap_or_else(|| self.dom.root());
        let mut tui = TuiEvent::paste(text);
        crate::tui_event::dispatch_to_live(&mut self.dom, target, &mut tui);
        self.redraw
            .note_if(tui.event.redraw_requested(), Redraw::Cascade);
        if tui.event.default_prevented() {
            return;
        }
        // Where the listeners left the focus and the caret.
        let editable = |node| crate::node::nearest_editable_ancestor(&self.dom, node);
        if self.dom.focused().and_then(editable).is_none() {
            return;
        }
        let Some(field) = self.dom.selection().and_then(|s| editable(s.focus.node)) else {
            return;
        };
        // An `<input>` holds one line: as in Chromium, the line breaks at
        // the end go and the others are spaces.
        let line;
        let text = if self.dom.node(field).tag_name() == Some("input") {
            let text = text.trim_end_matches(['\r', '\n']);
            line = text.replace("\r\n", " ").replace(['\r', '\n'], " ");
            &line
        } else {
            text
        };
        // Nothing to paste is no edit: it does not delete the selection.
        if text.is_empty() {
            return;
        }
        let paste = rdom_core::InputType::InsertFromPaste;
        let _ = crate::runtime::editing::insert_at_selection_as(&mut self.dom, text, paste);
    }
}

/// Alt+Left and Alt+Right: back and forward, as in browsers. Not consumed
/// where there is no entry to go to.
fn try_handle_navigation_key(dom: &mut TuiDom, key: KeyEvent) -> bool {
    use crate::runtime::navigation::{NavigationError, steps};
    let by = match key.code {
        KeyCode::Left => -1,
        KeyCode::Right => 1,
        _ => return false,
    };
    key.modifiers == KeyModifiers::ALT
        && steps::step(dom, by, true) != Err(NavigationError::NoEntry)
}

/// Try to consume `key` as a clipboard shortcut (Ctrl-C / Ctrl-X /
/// Ctrl-V, or their Cmd-variants on macOS). Returns `true` when
/// the key was claimed — caller skips the rest of its keydown
/// pipeline (including the "Ctrl-C = quit" fallback).
///
/// Rules:
/// - **`copy` / `cut`**: only fire when the selection is
///   non-collapsed. Otherwise the key falls through (so Ctrl-C
///   without a selection still quits).
/// - **`paste`**: always fires when a focused element exists (or
///   the root as fallback). Clipboard may return `None` — the
///   event still fires so apps can trigger paste-empty UX.
fn try_handle_clipboard_key<B: Backend>(app: &mut App<B>, key: crossterm::event::KeyEvent) -> bool {
    let ctrl_or_super = key.modifiers.contains(KeyModifiers::CONTROL)
        || key.modifiers.contains(KeyModifiers::SUPER);
    if !ctrl_or_super {
        return false;
    }

    match key.code {
        KeyCode::Char('c') | KeyCode::Char('C') => do_copy(app),
        KeyCode::Char('x') | KeyCode::Char('X') => do_cut(app),
        KeyCode::Char('v') | KeyCode::Char('V') => do_paste(app),
        _ => false,
    }
}

fn do_copy<B: Backend>(app: &mut App<B>) -> bool {
    let Some((text, _range)) =
        crate::runtime::selection::clipboard::current_selection_text(&app.dom)
    else {
        return false;
    };
    let target = crate::runtime::selection::clipboard::copy_target(&app.dom)
        .unwrap_or_else(|| app.dom.root());
    let mut tui = TuiEvent::copy(text.clone());
    crate::tui_event::dispatch_to_live(&mut app.dom, target, &mut tui);
    if !tui.event.default_prevented() {
        app.clipboard.write_text(text);
    }
    true
}

fn do_cut<B: Backend>(app: &mut App<B>) -> bool {
    let Some((text, _range)) =
        crate::runtime::selection::clipboard::current_selection_text(&app.dom)
    else {
        return false;
    };
    let target = crate::runtime::selection::clipboard::copy_target(&app.dom)
        .unwrap_or_else(|| app.dom.root());
    let mut tui = TuiEvent::cut(text.clone());
    crate::tui_event::dispatch_to_live(&mut app.dom, target, &mut tui);
    if !tui.event.default_prevented() {
        app.clipboard.write_text(text);
        // If the cut target is an editable, delete the selected
        // range. Routes through `insert_at_selection(dom, "")` so
        // the delete fires `beforeinput`/`input` events and lands an
        // undo entry. Non-editable cut is copy-only (matches what
        // selection-in-prose "Cmd-X" usually does — copies but
        // doesn't delete, since prose isn't editable).
        if crate::node::nearest_editable_ancestor(&app.dom, target).is_some() {
            let _ = crate::runtime::editing::insert_at_selection_as(
                &mut app.dom,
                "",
                rdom_core::InputType::DeleteByCut,
            );
        }
    }
    true
}

/// Undo / redo keydown default. Intercepts Ctrl-Z (or Cmd-Z) as
/// undo and Ctrl-Y / Ctrl-Shift-Z (or Cmd-Shift-Z) as redo. Gates
/// on focused editable; routes through `runtime::editing::undo_last`
/// / `redo_last`.
///
/// Runs before the movement / character handler so a bare 'z' still
/// types as text in an editable.
fn try_handle_history_key(dom: &mut TuiDom, key: crossterm::event::KeyEvent) -> bool {
    let ctrl_or_super = key.modifiers.contains(KeyModifiers::CONTROL)
        || key.modifiers.contains(KeyModifiers::SUPER);
    if !ctrl_or_super {
        return false;
    }
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    let is_undo = matches!(key.code, KeyCode::Char('z') | KeyCode::Char('Z')) && !shift;
    let is_redo = matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y'))
        || (matches!(key.code, KeyCode::Char('z') | KeyCode::Char('Z')) && shift);

    if is_undo {
        matches!(
            crate::runtime::editing::undo_last(dom),
            crate::runtime::editing::UndoOutcome::Applied
        )
    } else if is_redo {
        matches!(
            crate::runtime::editing::redo_last(dom),
            crate::runtime::editing::UndoOutcome::Applied
        )
    } else {
        false
    }
}

fn do_paste<B: Backend>(app: &mut App<B>) -> bool {
    let text = app.clipboard.read_text().unwrap_or_default();
    app.paste(&text);
    true
}

/// Editable-keydown default action. Returns `true` when the key
/// was consumed (caller skips remaining defaults like Tab nav).
///
/// Runs in order:
/// 1. **Movement / deletion** — bare arrows, Ctrl+arrows, Home/End,
///    Ctrl+Home/End, Backspace, Delete. Routed through
///    `runtime::editing::movement`. Shift+arrow is already handled
///    upstream by `selection::keyboard`.
/// 2. **Printable character insert** — falls through when movement
///    didn't match. Plain chars (no Ctrl/Super) insert at the
///    current selection via `insert_at_selection`. Control
///    combinations belong to clipboard / selection paths which
///    already ran upstream.
fn try_handle_editable_key(dom: &mut TuiDom, key: crossterm::event::KeyEvent) -> bool {
    // Focused element must have an editable ancestor.
    let Some(focused) = dom.focused() else {
        return false;
    };
    if crate::node::nearest_editable_ancestor(dom, focused).is_none() {
        return false;
    };

    // Undo / redo. Ctrl-Z / Cmd-Z undoes; Ctrl-Y or Cmd-Shift-Z /
    // Ctrl-Shift-Z redoes. Must run before movement/character so a
    // bare 'z' in an editable doesn't short-circuit into character
    // insertion instead.
    if try_handle_history_key(dom, key) {
        return true;
    }

    // Movement / deletion keys.
    if crate::runtime::editing::movement::try_handle_movement_key(dom, key) {
        return true;
    }

    // Enter handling. `<input>` is single-line: bare Enter is
    // consumed but inserts nothing (form-submit handled separately).
    // Other editables (`<textarea>`, contenteditable) insert a
    // literal `\n` — `white-space: pre` on the textarea turns it
    // into a visible hard break.
    if matches!(key.code, KeyCode::Enter)
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER | KeyModifiers::ALT)
    {
        let editable = crate::node::nearest_editable_ancestor(dom, focused);
        let is_input = editable
            .map(|id| dom.node(id).tag_name() == Some("input"))
            .unwrap_or(false);
        if is_input {
            return true;
        }
        let outcome = crate::runtime::editing::insert_at_selection(dom, "\n");
        return matches!(
            outcome,
            crate::runtime::editing::EditOutcome::Applied
                | crate::runtime::editing::EditOutcome::Prevented
        );
    }

    // Printable character insert. Skip modifier combos that belong
    // to other default actions upstream.
    if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::SUPER)
    {
        return false;
    }
    let ch = match key.code {
        KeyCode::Char(c) if !c.is_control() => c,
        _ => return false,
    };
    // Typing over a selection is still `insertText` (and opens a
    // typing group that the following keystrokes join).
    let outcome = crate::runtime::editing::insert_at_selection_as(
        dom,
        &ch.to_string(),
        rdom_core::InputType::InsertText,
    );
    matches!(
        outcome,
        crate::runtime::editing::EditOutcome::Applied
            | crate::runtime::editing::EditOutcome::Prevented
    )
}
