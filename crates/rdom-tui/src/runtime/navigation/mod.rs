//! Location, history and links: the web's Navigation API (HTML §7.2.7) for
//! an app's screens. The rules and why are in `specs/NAVIGATION.md`.
//!
//! - [`TuiDocAccessors::location`](crate::TuiDocAccessors::location) says
//!   where the app is, [`navigation`](crate::TuiDocAccessors::navigation)
//!   goes elsewhere.
//! - One `navigate` listener shows the screens, with
//!   [`TuiNavigate::intercept`].
//!
//! `state` is the history, `steps` a navigation, `restore` the scroll and the focus of
//! the screen it leads to.

use std::any::Any;
use std::pin::Pin;
use std::rc::Rc;

use rdom_core::{AbortSignal, Location, NavigationKey};

use crate::runtime::tasks::DomHandle;
use crate::{TuiDom, TuiEventCtx};

pub(crate) mod restore;
pub(crate) mod state;
pub(crate) mod steps;

#[cfg(test)]
mod tests;

use state::state;
use steps::To;

/// Goes to other screens and through the history: `window.navigation`, from
/// [`TuiDocAccessors::navigation`](crate::TuiDocAccessors::navigation).
///
/// ```
/// # use rdom_tui::prelude::*;
/// # fn deleted(ctx: &mut TuiEventCtx<'_>) {
/// ctx.dom.navigation().navigate("/pods").ok();
/// # }
/// ```
pub struct Navigation<'a> {
    dom: &'a mut TuiDom,
}

impl<'a> Navigation<'a> {
    pub(crate) fn new(dom: &'a mut TuiDom) -> Self {
        Self { dom }
    }

    /// Go where a link with this `href` leads. The `navigate` listeners run
    /// now, the screen's handler right after the current callback. An `href`
    /// for another program (`https:`, `mailto:`) opens there.
    pub fn navigate(&mut self, href: &str) -> Result<(), NavigationError> {
        self.navigate_with(href, NavigateOptions::new())
    }

    /// [`navigate`](Self::navigate) with `options`.
    pub fn navigate_with(
        &mut self,
        href: &str,
        options: NavigateOptions,
    ) -> Result<(), NavigationError> {
        steps::to_href(self.dom, href, options, false)
    }

    /// Show the current screen again.
    pub fn reload(&mut self) -> Result<(), NavigationError> {
        steps::go(self.dom, To::Again, false)
    }

    /// To the entry before the current one.
    pub fn back(&mut self) -> Result<(), NavigationError> {
        steps::step(self.dom, -1, false)
    }

    /// To the entry after the current one.
    pub fn forward(&mut self) -> Result<(), NavigationError> {
        steps::step(self.dom, 1, false)
    }

    /// To the entry `key` names.
    pub fn traverse_to(&mut self, key: NavigationKey) -> Result<(), NavigationError> {
        steps::go(self.dom, To::Entry(key), false)
    }

    /// Whether there is an entry to go [`back`](Self::back) to.
    pub fn can_go_back(&mut self) -> bool {
        state(self.dom).beside(-1).is_some()
    }

    /// Whether there is an entry to go [`forward`](Self::forward) to.
    pub fn can_go_forward(&mut self) -> bool {
        state(self.dom).beside(1).is_some()
    }

    /// The history, oldest first: fifty entries at most.
    pub fn entries(&mut self) -> Vec<NavigationEntry> {
        state(self.dom).entries.clone()
    }

    /// The entry the app is at.
    pub fn current_entry(&mut self) -> NavigationEntry {
        state(self.dom).here().clone()
    }

    /// Keep `value` with the current entry, for when the app comes back to
    /// it: `updateCurrentEntry()`.
    pub fn set_state<T: 'static>(&mut self, value: T) {
        state(self.dom).here_mut().state = Some(Rc::new(value));
        steps::fire(self.dom, "currententrychange");
    }

    /// Aborts when the app leaves the current screen. For work that goes on
    /// after the screen is shown, a log or a watch:
    ///
    /// ```
    /// # use rdom_tui::prelude::*;
    /// # async fn next_line() -> Option<String> { None }
    /// # fn show_log(ctx: &mut TuiTimerCtx<'_>, log: NodeId) {
    /// let left = ctx.dom.navigation().signal();
    /// ctx.spawn(async move |page| {
    ///     while let Ok(Some(line)) = left.until_aborted(next_line()).await {
    ///         page.with(|ctx| {
    ///             let text = ctx.dom.create_text_node(&line);
    ///             ctx.dom.append_child(log, text).ok();
    ///         });
    ///     }
    /// });
    /// # }
    /// # use rdom_tui::runtime::timers::TimerCtx as TuiTimerCtx;
    /// ```
    pub fn signal(&mut self) -> AbortSignal {
        state(self.dom).screen.signal()
    }
}

impl std::fmt::Debug for Navigation<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Navigation").finish_non_exhaustive()
    }
}

/// How [`Navigation::navigate_with`] goes there (`NavigationNavigateOptions`).
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct NavigateOptions {
    replace: bool,
    state: Option<Rc<dyn Any>>,
}

impl NavigateOptions {
    /// A new entry, without a state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Take the place of the current entry, so Back does not lead to it: for
    /// a form that was sent, a page that was deleted.
    pub fn replace(mut self, replace: bool) -> Self {
        self.replace = replace;
        self
    }

    /// Keep `value` with the entry: [`NavigationEntry::state`].
    pub fn state<T: 'static>(mut self, value: T) -> Self {
        self.state = Some(Rc::new(value));
        self
    }
}

impl std::fmt::Debug for NavigateOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigateOptions")
            .field("replace", &self.replace)
            .field("state", &self.state.is_some())
            .finish()
    }
}

/// A place in the history (`NavigationHistoryEntry`).
#[derive(Clone)]
pub struct NavigationEntry {
    key: NavigationKey,
    location: Location,
    state: Option<Rc<dyn Any>>,
    /// The scroll and the focus when it was left.
    saved: Option<Rc<restore::Saved>>,
}

impl NavigationEntry {
    /// Its name, for [`Navigation::traverse_to`].
    pub fn key(&self) -> NavigationKey {
        self.key
    }

    /// Where it is.
    pub fn location(&self) -> &Location {
        &self.location
    }

    /// What [`NavigateOptions::state`] or [`Navigation::set_state`] kept
    /// here, if it is a `T`.
    pub fn state<T: 'static>(&self) -> Option<Rc<T>> {
        self.state.clone()?.downcast().ok()
    }
}

impl std::fmt::Debug for NavigationEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigationEntry")
            .field("key", &self.key)
            .field("location", &self.location.href())
            .finish_non_exhaustive()
    }
}

/// Why the app did not go there. Nothing changed then, unless a listener
/// redirected: that is `Canceled` too, and the app is where it led.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NavigationError {
    /// A `navigate` listener prevented it, or went elsewhere. The location
    /// tells which.
    Canceled,
    /// There is no such entry.
    NoEntry,
    /// It is not in the app, and nothing here opens it: `//host`, a scheme
    /// of the app's own.
    InvalidUrl,
    /// Listeners or handlers that go elsewhere again and again.
    TooManyRedirects,
}

impl std::fmt::Display for NavigationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Canceled => "a navigate listener canceled it",
            Self::NoEntry => "the history has no such entry",
            Self::InvalidUrl => "not a location in the app",
            Self::TooManyRedirects => "too many redirects",
        })
    }
}

impl std::error::Error for NavigationError {}

/// What shows a screen, once the location changed.
pub(crate) type Handler = Box<dyn FnOnce(DomHandle) -> Pin<Box<dyn Future<Output = ()>>>>;

/// `NavigateEvent.intercept()`, on the context of a `navigate` listener.
pub trait TuiNavigate: crate::sealed::Sealed {
    /// Show the destination with `handler`: a new screen. It runs once the
    /// location changed, before the next frame, and may wait as a
    /// [`spawn`](crate::TuiTimers::spawn)ed task does.
    ///
    /// ```
    /// use rdom_tui::prelude::*;
    ///
    /// let mut dom = TuiDom::new();
    /// let root = dom.root();
    /// let main = dom.create_element("main");
    /// dom.append_child(root, main).unwrap();
    /// dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
    ///     ctx.intercept(async move |page| show(page, main).await);
    /// })
    /// .unwrap();
    ///
    /// async fn show(page: DomHandle, main: NodeId) {
    ///     let at = page.with(|ctx| ctx.dom.location());
    ///     let title = match at.segments()[..] {
    ///         [] => "home".to_string(),
    ///         ["pods", name] => format!("pod {name}"),
    ///         _ => "not found".to_string(),
    ///     };
    ///     page.with(|ctx| ctx.dom.set_text_content(main, &title).ok());
    /// }
    ///
    /// let terminal = Terminal::new(TestBackend::new(20, 3)).unwrap();
    /// let mut app = App::with_backend(dom, Stylesheet::new(), terminal)
    ///     .unwrap()
    ///     .with_location("/pods/web")
    ///     .unwrap();
    /// app.draw_if_dirty().unwrap();
    /// assert_eq!(app.dom().node(main).text_content(), "pod web");
    /// ```
    ///
    /// - It ends when the screen is shown. What goes on after that is
    ///   spawned with [`Navigation::signal`].
    /// - When the app leaves before, it is dropped where it waits.
    /// - A change of the fragment alone is the same screen: the handler does
    ///   not run, and the page scrolls to the element.
    ///
    /// # Panics
    ///
    /// Outside a `navigate` listener, and when no `App` runs the document.
    fn intercept<F>(&mut self, handler: F)
    where
        F: AsyncFnOnce(DomHandle) + 'static;
}

impl TuiNavigate for TuiEventCtx<'_> {
    #[track_caller]
    fn intercept<F>(&mut self, handler: F)
    where
        F: AsyncFnOnce(DomHandle) + 'static,
    {
        let signal = self.event.detail.as_navigate().map(|d| d.signal.clone());
        let handler: Handler = Box::new(|page| Box::pin(async move { handler(page).await }));
        steps::intercept(self.dom, signal, handler);
    }
}
