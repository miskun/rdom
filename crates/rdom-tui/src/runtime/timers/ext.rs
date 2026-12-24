//! [`TuiTimers`]: what `window` offers a script, on the contexts of
//! listeners, ticks and injected closures, routed to the scheduler installed
//! as current.

use rdom_core::AbortSignal;

use super::{TimerCtx, TimerId, current, with_current};
use crate::runtime::tasks::{self, DomHandle};
use crate::runtime::{AppHandle, StylesheetId};
use crate::style::Stylesheet;

/// What `window` offers a script, on every context code of the app gets:
/// timers (`set_timeout`, `request_animation_frame`, …), tasks that wait
/// ([`spawn`](Self::spawn)), and the document's stylesheets. A
/// [`TimerCtx`] has the same methods of its own.
///
/// Routes to the scheduler of the `App` currently running user code on
/// this thread — installed around event dispatch, ticks, timer pumps,
/// injected closures, animation events, and autoscroll — so it works
/// from a listener regardless of how that listener was reached. What hands
/// something back panics when no `App` is active at all (a listener fired
/// from a bare `Dom::dispatch_event` in a test with no `App`), and
/// [`spawn`](Self::spawn) with it.
///
/// Which to use for work that takes time:
///
/// | The work | Use |
/// |---|---|
/// | is `async` (a request, a query, a channel) | [`spawn`](Self::spawn) |
/// | blocks (a big file, heavy computing) | a thread, then [`AppHandle::inject`] |
/// | sends results for as long as the app runs | one [`spawn`](Self::spawn) that loops over a channel |
/// | is only "later" or "every so often" | [`set_timeout`](Self::set_timeout), [`set_interval`](Self::set_interval) |
/// | is replaced by newer work | the above, with an [`AbortSignal`] |
///
/// The chapter "Background work" of `docs/RECIPES.md`, in this crate's
/// source, has an example of each.
pub trait TuiTimers: crate::sealed::Sealed {
    /// Run `callback` once, `delay_ms` from now.
    fn set_timeout(
        &mut self,
        callback: impl FnOnce(&mut TimerCtx<'_>) + 'static,
        delay_ms: u32,
    ) -> TimerId {
        with_current(|s| s.set_timeout(callback, delay_ms))
            .expect("set_timeout: no App is running on this thread")
    }

    fn clear_timeout(&mut self, id: TimerId) {
        with_current(|s| s.clear_timeout(id));
    }

    /// Run `callback` every `period_ms` until it returns `false` or
    /// [`clear_interval`](Self::clear_interval). For what changes with time,
    /// a clock say. To look whether work is done, do not: its result comes
    /// by itself with [`spawn`](Self::spawn) or [`AppHandle::inject`].
    fn set_interval(
        &mut self,
        callback: impl FnMut(&mut TimerCtx<'_>) -> bool + 'static,
        period_ms: u32,
    ) -> TimerId {
        with_current(|s| s.set_interval(callback, period_ms))
            .expect("set_interval: no App is running on this thread")
    }

    fn clear_interval(&mut self, id: TimerId) {
        with_current(|s| s.clear_interval(id));
    }

    fn request_animation_frame(
        &mut self,
        callback: impl FnOnce(&mut TimerCtx<'_>, f64) + 'static,
    ) -> TimerId {
        with_current(|s| s.request_animation_frame(callback))
            .expect("request_animation_frame: no App is running on this thread")
    }

    fn cancel_animation_frame(&mut self, id: TimerId) {
        with_current(|s| s.cancel_animation_frame(id));
    }

    fn queue_microtask(&mut self, callback: impl FnOnce(&mut TimerCtx<'_>) + 'static) {
        with_current(|s| s.queue_microtask(callback));
    }

    /// Run an async closure beside the app, which goes on answering input
    /// while it waits: what calling an `async` function from a listener is on
    /// the web. It reaches the DOM through its [`DomHandle`], between waits.
    ///
    /// ```
    /// use rdom_tui::prelude::*;
    ///
    /// # async fn load() -> Result<String, String> { Ok("ready".into()) }
    /// let mut dom = TuiDom::new();
    /// let root = dom.root();
    /// let button = dom.create_element("button");
    /// let status = dom.create_element("p");
    /// dom.append_child(root, button).unwrap();
    /// dom.append_child(root, status).unwrap();
    /// dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
    ///     ctx.dom.set_text_content(status, "loading …").ok();
    ///     ctx.spawn(async move |page| {
    ///         let said = match load().await {
    ///             Ok(answer) => answer,
    ///             Err(why) => format!("failed: {why}"),
    ///         };
    ///         page.with(|ctx| ctx.dom.set_text_content(status, &said).ok());
    ///     });
    /// })
    /// .unwrap();
    /// # let terminal = Terminal::new(TestBackend::new(20, 3)).unwrap();
    /// # let mut app = App::with_backend(dom, Stylesheet::new(), terminal).unwrap();
    /// # app.handle().inject(move |ctx| {
    /// #     ctx.dom.node_mut(button).click();
    /// # });
    /// # app.advance(0).unwrap();
    /// ```
    ///
    /// - It starts once the listeners of the event have run, so
    ///   `prevent_default` belongs before it.
    /// - An element that goes away ends nothing, as on the web; using its id
    ///   then is an error. An [`AbortSignal`] ends work nobody wants:
    ///   [`AbortSignal::until_aborted`].
    /// - A panic in it is a panic in a listener. When the app ends, the tasks
    ///   left are dropped, after the terminal is restored.
    /// - Any future works. One that needs tokio finds it when the app runs
    ///   inside a multi-thread runtime (`#[tokio::main]` as it is).
    /// - Work that blocks would hold up the app: that is for a thread, see
    ///   [`AppHandle::inject`].
    fn spawn<F>(&mut self, task: F)
    where
        F: AsyncFnOnce(DomHandle) + 'static,
    {
        let scheduler = current().expect("spawn: no App is running on this thread");
        tasks::spawn(&scheduler, task);
    }

    /// A handle to the running [`App`](crate::App), for another thread to
    /// hand it a result with ([`AppHandle::inject`]), and for
    /// [`quit`](AppHandle::quit).
    fn app_handle(&self) -> AppHandle {
        with_current(|s| AppHandle::from_shared(s.shared.clone()))
            .expect("app_handle: no App is running on this thread")
    }

    /// A signal that aborts `delay_ms` from now, with
    /// [`AbortError::TimedOut`](crate::AbortError::TimedOut):
    /// `AbortSignal.timeout()`. With [`AbortSignal::any`] it limits work that
    /// something else may end too.
    fn abort_timeout(&mut self, delay_ms: u32) -> AbortSignal {
        with_current(|s| s.abort_timeout(delay_ms))
            .expect("abort_timeout: no App is running on this thread")
    }

    /// Replace every stylesheet of the App with `sheet`, once this listener
    /// returns: `document.adoptedStyleSheets = [sheet]`. See
    /// [`App::set_stylesheet`](crate::App::set_stylesheet).
    fn set_stylesheet(&mut self, sheet: Stylesheet) -> StylesheetId {
        with_current(|s| s.sheets.set(sheet))
            .expect("set_stylesheet: no App is running on this thread")
    }

    /// Add `sheet` after the App's others, once this listener returns:
    /// `document.adoptedStyleSheets.push(sheet)`. The id takes it off again.
    fn push_stylesheet(&mut self, sheet: Stylesheet) -> StylesheetId {
        with_current(|s| s.sheets.push(sheet))
            .expect("push_stylesheet: no App is running on this thread")
    }

    /// Take the sheet `id` off once this listener returns.
    fn remove_stylesheet(&mut self, id: StylesheetId) {
        with_current(|s| s.sheets.remove(id));
    }
}

impl TuiTimers for crate::TuiEventCtx<'_> {}
impl TuiTimers for crate::AppContext<'_> {}
