//! URL opening — cross-platform hand-off to the OS for external
//! links. Used by the `<a href>` click default action (Phase C.2).
//!
//! ## Trait seam
//!
//! Apps plug a concrete [`UrlOpener`] into `App::with_url_opener`.
//! Production uses [`SystemUrlOpener`] (shells out via the `open`
//! crate); tests use [`MemoryUrlOpener`] which records calls
//! without touching the real OS.
//!
//! Mirrors the `Clipboard` trait in
//! `runtime::selection::clipboard` — same "stub the side-effect
//! boundary" pattern, same test ergonomics.
//!
//! ## Scope (v1)
//!
//! The runtime only calls `open` for URLs with an HTML-standard
//! **external** scheme: `http`, `https`, `mailto`, `ftp`, `file`.
//! (Plus `tel`, `sms`, `data`, `blob` — matching MDN's `<a href>`
//! spec. `javascript:` is intentionally excluded for security.)
//! A link without a scheme leads into the app: `runtime::navigation`.

use std::cell::RefCell;
use std::rc::Rc;

/// Open `url` in the system's default handler. Implementations are
/// interior-mutable so a single `Rc<dyn UrlOpener>` can be shared
/// across the App, its event listeners, and test assertions.
pub trait UrlOpener: 'static {
    /// Hand `url` off. Errors are swallowed at this boundary —
    /// the user has already clicked, there's nothing a handler
    /// can do about a missing platform handler.
    fn open(&self, url: &str);
}

/// Shareable "current url opener" handle. Double-`Rc` lets `App`
/// keep one of these as a field while the click listener holds
/// an independent clone; inner `RefCell` lets
/// [`App::with_url_opener`](crate::App::with_url_opener) swap the backend at any time, with the
/// swap visible to the listener on the next click.
pub type SharedOpener = Rc<RefCell<Rc<dyn UrlOpener>>>;

/// Production opener. Wraps the `open` crate which probes for the
/// right platform invocation (`xdg-open` on Linux, `open` on macOS,
/// `start` on Windows). Zero-cost when idle.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemUrlOpener;

impl UrlOpener for SystemUrlOpener {
    fn open(&self, url: &str) {
        let _ = open::that(url);
    }
}

/// Test opener. Records every URL opened in an internal log,
/// retrievable via [`opened`](Self::opened). Used by app tests
/// so they don't shell out to the user's browser when
/// `<a href>` click defaults fire.
#[derive(Debug, Default)]
pub struct MemoryUrlOpener {
    opened: RefCell<Vec<String>>,
}

impl MemoryUrlOpener {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot of every URL `open` was called with, in order.
    pub fn opened(&self) -> Vec<String> {
        self.opened.borrow().clone()
    }
}

impl UrlOpener for MemoryUrlOpener {
    fn open(&self, url: &str) {
        self.opened.borrow_mut().push(url.to_string());
    }
}

/// The scheme of `url` as written, or empty when it has none (a path, a
/// fragment): [`Location::scheme_of`](rdom_core::Location::scheme_of).
pub fn scheme_of(url: &str) -> &str {
    rdom_core::Location::scheme_of(url).unwrap_or_default()
}

/// Is `scheme` one the runtime will hand off to the OS?
/// The allowlist matches MDN's `<a href>` scheme list minus
/// `javascript:` (security risk, explicitly excluded).
pub fn is_external_scheme(scheme: &str) -> bool {
    // Case-insensitive comparison: `Mailto:`, `MAILTO:`, `mailto:`
    // all count. Allocates once per check but schemes are short
    // and this is called at most once per click.
    matches!(
        scheme.to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto" | "tel" | "sms" | "ftp" | "file" | "data" | "blob"
    )
}

#[cfg(test)]
mod tests;
