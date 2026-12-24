//! A navigation, step by step: the `navigate` event, the commit, the
//! handlers, and what follows when they have ended.
//!
//! Code of the app runs at each [`fire`], abort and flush, and may navigate
//! in turn; the state is read again after each.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::Rc;

use rdom_core::{
    AbortController, AbortSignal, Event, EventDetail, Location, NavigateDetail, NavigationKey,
    NavigationType,
};

use super::restore::{self, Before};
use super::state::{Asking, Loading, Opener, State, state};
use super::{Handler, NavigateOptions, NavigationError};
use crate::TuiDom;
use crate::runtime::layout_flush::flush_layout;
use crate::runtime::tasks;
use crate::runtime::timers::{self, SchedulerGuard, SharedScheduler};
use crate::runtime::url_opener::is_external_scheme;

/// From listener to listener, as fetch allows (Fetch §4.4).
const MAX_REDIRECTS: u32 = 20;
/// Navigations in one round of the loop.
const MAX_IN_ROUND: u32 = 100;

/// Where `dom` is.
pub(crate) fn location(dom: &TuiDom) -> Location {
    let state = dom.document_data::<State>();
    state.map(|s| s.here().location.clone()).unwrap_or_default()
}

/// Where to.
pub(crate) enum To {
    /// The first screen, where the app starts.
    Start,
    Location(Location, NavigateOptions),
    /// The current entry again.
    Again,
    Entry(NavigationKey),
}

/// An `App` with this scheduler runs `dom` from now on.
pub(crate) fn run_by_app(dom: &mut TuiDom, scheduler: &SharedScheduler) {
    let state = state(dom);
    state.scheduler = Some(Rc::downgrade(scheduler));
    state.started = false;
    state.in_round = 0;
}

/// Start at `href`.
pub(crate) fn start_at(dom: &mut TuiDom, href: &str) -> Result<(), NavigationError> {
    let to = Location::parse(href).ok_or(NavigationError::InvalidUrl)?;
    if state(dom).started {
        return go(dom, To::Location(to, NavigateOptions::new()), false);
    }
    let state = state(dom);
    state.start = to.clone();
    state.here_mut().location = to;
    Ok(())
}

/// Where the app was asked to start, whatever its listeners made of it.
pub(crate) fn started_at(dom: &TuiDom) -> Location {
    let state = dom.document_data::<State>();
    state.map(|s| s.start.clone()).unwrap_or_default()
}

/// The first navigation, unless code of the app navigated before.
pub(crate) fn start(dom: &mut TuiDom) {
    if !state(dom).started {
        // Canceled, there is no screen until the app goes somewhere.
        let _ = go(dom, To::Start, false);
    }
}

/// A round of the loop begins: what counts within one starts anew.
pub(crate) fn new_round(dom: &mut TuiDom) {
    if let Some(state) = dom.document_data_mut::<State>() {
        state.in_round = 0;
    }
}

/// Where a link with `href` leads: in the app, or to another program.
pub(crate) fn to_href(
    dom: &mut TuiDom,
    href: &str,
    options: NavigateOptions,
    by_person: bool,
) -> Result<(), NavigationError> {
    // As the URL parser strips it.
    let href = href.trim_matches(|c: char| c <= ' ');
    let href = &*href.replace(['\t', '\n', '\r'], "");
    if let Some(scheme) = Location::scheme_of(href)
        && is_external_scheme(scheme)
    {
        let opener = dom.document_data::<Opener>().map(|o| o.0.borrow().clone());
        opener.ok_or(NavigationError::InvalidUrl)?.open(href);
        return Ok(());
    }
    let to = location(dom).join(href);
    let to = to.ok_or(NavigationError::InvalidUrl)?;
    go(dom, To::Location(to, options), by_person)
}

/// Back (-1) or forward (1).
pub(crate) fn step(dom: &mut TuiDom, by: isize, by_person: bool) -> Result<(), NavigationError> {
    let key = state(dom).beside(by).ok_or(NavigationError::NoEntry)?;
    go(dom, To::Entry(key), by_person)
}

/// A navigation (HTML §7.4.2.2, §7.2.7.10), and those its listeners make of
/// it.
pub(crate) fn go(dom: &mut TuiDom, to: To, by_person: bool) -> Result<(), NavigationError> {
    if let To::Entry(key) = to
        && state(dom).index(key).is_none()
    {
        return Err(NavigationError::NoEntry);
    }
    if matches!(to, To::Entry(key) if key == state(dom).here().key) {
        // Is there already.
        return Ok(());
    }
    if let Some(asking) = &mut state(dom).asking {
        asking.redirect = Some((to, by_person));
        return Ok(());
    }
    let scheduler = state(dom).scheduler();
    if scheduler.is_some() && timers::current().is_none() {
        // From outside the loop: a round of its own.
        new_round(dom);
    }
    // The listeners' `spawn` and timers go to the document's own `App`.
    let _current = scheduler.as_ref().map(SchedulerGuard::install);
    let first = Redirect {
        to,
        by_person,
        replaces: false,
    };
    let mut next = ask_and_commit(dom, first)?;
    let mut redirects = 0;
    while let Some(redirect) = next {
        redirects += 1;
        if redirects > MAX_REDIRECTS {
            return Err(NavigationError::TooManyRedirects);
        }
        next = ask_and_commit(dom, redirect)?;
    }
    match redirects {
        0 => Ok(()),
        _ => Err(NavigationError::Canceled),
    }
}

/// Where to go next.
struct Redirect {
    to: To,
    by_person: bool,
    /// The one before would have replaced its entry, so this does.
    replaces: bool,
}

/// One navigation; `Some` when a listener went elsewhere.
fn ask_and_commit(dom: &mut TuiDom, next: Redirect) -> Result<Option<Redirect>, NavigationError> {
    let (to, by_person) = (next.to, next.by_person);
    let s = state(dom);
    if s.scheduler().is_some() && s.in_round >= MAX_IN_ROUND {
        return Err(NavigationError::TooManyRedirects);
    }
    s.in_round += 1;
    let id = s.number();
    let from = s.here().location.clone();
    let (destination, kind, key, options) = match to {
        To::Start => (from.clone(), NavigationType::Replace, None, None),
        To::Again => (from.clone(), NavigationType::Reload, None, None),
        To::Entry(key) => {
            let at = s.index(key).ok_or(NavigationError::NoEntry)?;
            let location = s.entries[at].location.clone();
            (location, NavigationType::Traverse, Some(key), None)
        }
        To::Location(location, options) => {
            let replaces = options.replace
                || next.replaces
                || s.in_handler()
                || !s.started
                || location == from;
            let kind = match replaces {
                true => NavigationType::Replace,
                false => NavigationType::Push,
            };
            (location, kind, None, Some(options))
        }
    };
    // Only on a screen there is: at the start nobody has shown it.
    let hash_change = s.started
        && destination.same_page(&from)
        && match kind {
            NavigationType::Traverse => destination != from,
            NavigationType::Reload => false,
            _ => destination.fragment_id().is_some(),
        };

    let controller = AbortController::new();
    let mut detail = NavigateDetail::new(destination.clone(), kind, controller.signal());
    detail.from = s.started.then_some(from);
    (detail.key, detail.hash_change) = (key, hash_change);
    detail.user_initiated = by_person && !s.by_code;
    s.asking = Some(Asking {
        signal: controller.signal(),
        handlers: Vec::new(),
        redirect: None,
    });
    let mut event = Event::new("navigate");
    event.detail = EventDetail::Navigate(Box::new(detail));
    let root = dom.root();
    let asked = catch_unwind(AssertUnwindSafe(|| {
        crate::tui_event::dispatch_event_to_live(dom, root, &mut event);
    }));
    let asking = state(dom).asking.take().expect("set above");
    if let Err(panic) = asked {
        resume_unwind(panic);
    }
    if asking.redirect.is_some() || event.default_prevented() {
        controller.abort();
        fire(dom, "navigateerror");
        let (to, by_person) = asking.redirect.ok_or(NavigationError::Canceled)?;
        return Ok(Some(Redirect {
            to,
            by_person,
            replaces: kind == NavigationType::Replace,
        }));
    }

    let handlers = if hash_change {
        Vec::new()
    } else {
        asking.handlers
    };
    let to = (destination, kind, key, options);
    commit(dom, id, to, handlers, controller)?;
    Ok(None)
}

type Committed = (
    Location,
    NavigationType,
    Option<NavigationKey>,
    Option<NavigateOptions>,
);

fn commit(
    dom: &mut TuiDom,
    id: u64,
    (location, kind, key, options): Committed,
    handlers: Vec<Handler>,
    controller: AbortController,
) -> Result<(), NavigationError> {
    // A screen that was not all there keeps what was saved when it was.
    if kind != NavigationType::Replace && state(dom).loading.is_none() {
        let saved = Some(Rc::new(restore::save(dom)));
        state(dom).here_mut().saved = saved;
    }
    let restores = matches!(kind, NavigationType::Traverse | NavigationType::Reload);
    let before = (!handlers.is_empty()).then(|| Before::now(dom));
    let intercepted = before.is_some();

    // The one step.
    let s = state(dom);
    match kind {
        NavigationType::Reload => {}
        NavigationType::Traverse => {
            let at = key.and_then(|k| s.index(k));
            s.current = at.ok_or(NavigationError::NoEntry)?;
        }
        _ if !s.started && options.is_none() => {}
        _ => s.enter(kind, location, options.unwrap_or_default()),
    }
    s.started = true;
    s.committed += 1;
    let this = s.committed;
    let mut left = Vec::new();
    let mut dropped = None;
    let old_handlers = s.handlers.clone();
    if let Some(before) = before {
        left.push(std::mem::replace(&mut s.screen, controller));
        left.push(std::mem::take(&mut s.visit));
        dropped = s.loading.replace(Loading {
            id,
            left: handlers.len(),
            restores,
            before,
        });
    } else {
        left.push(std::mem::replace(&mut s.visit, controller));
    }

    for controller in left {
        controller.abort();
    }
    if intercepted && let Some(scheduler) = state(dom).scheduler() {
        // A turn for each of those left, which drops it, before the new
        // ones have their first.
        let mut scheduler = scheduler.borrow_mut();
        old_handlers
            .into_iter()
            .for_each(|t| scheduler.queue_turn(t));
    }
    if dropped.is_some() {
        fire(dom, "navigateerror");
    }
    fire(dom, "currententrychange");
    if !intercepted {
        // Unless one of those went on.
        if state(dom).committed == this {
            finish(dom, restores, None);
        }
        return Ok(());
    }
    // Unless one of those went on to another screen.
    if state(dom).loading.as_ref().is_some_and(|l| l.id == id) {
        for handler in handlers {
            run_handler(dom, id, handler);
        }
    }
    Ok(())
}

/// Run `handler` as a task that ends with the screen: once that is left it
/// has no turn again.
fn run_handler(dom: &mut TuiDom, id: u64, handler: Handler) {
    let s = state(dom);
    let scheduler = s.scheduler().expect("`intercept` asked for one");
    let signal = s.screen.signal();
    let task = tasks::spawn(&scheduler, async move |page| {
        // Left, or shown: `ended` tells them apart.
        let _ = signal.until_aborted(handler(page.clone())).await;
        page.with(|ctx| ended(ctx.dom, id));
    });
    state(dom).handlers.push(task);
}

/// A handler of the navigation `id` has ended, or was dropped.
fn ended(dom: &mut TuiDom, id: u64) {
    let s = state(dom);
    let running = s.scheduler().and_then(|s| tasks::running(&s));
    s.handlers.retain(|t| Some(*t) != running);
    let Some(loading) = s.loading.as_mut().filter(|l| l.id == id) else {
        return;
    };
    loading.left -= 1;
    if loading.left > 0 {
        return;
    }
    let sheets_wait = state(dom)
        .scheduler()
        .is_some_and(|s| !s.borrow().sheets.is_empty());
    // Else it is put in place in the next frame, once the styles of the
    // screen are known: `App::settle_screen`.
    if !sheets_wait && flush_layout(dom).is_current() {
        settle(dom, Some(id));
    }
}

/// Whether a screen is all there but for its scroll and its focus.
pub(crate) fn unsettled(dom: &TuiDom) -> bool {
    let state = dom.document_data::<State>();
    let loading = state.and_then(|s| s.loading.as_ref());
    loading.is_some_and(|l| l.left == 0)
}

/// Put the scroll and the focus of the screen in place, of the navigation
/// `only` if given.
pub(crate) fn settle(dom: &mut TuiDom, only: Option<u64>) {
    let loading = &mut state(dom).loading;
    let there = loading.take_if(|l| l.left == 0 && only.is_none_or(|id| l.id == id));
    if let Some(loading) = there {
        finish(dom, loading.restores, Some(loading.before));
    }
}

fn finish(dom: &mut TuiDom, restores: bool, before: Option<Before>) {
    let here = state(dom).here();
    let at = here.location.clone();
    let saved = here.saved.clone().filter(|_| restores);
    let there = restore::finish(dom, &at, saved.as_deref(), before);
    fire(
        dom,
        ["navigateerror", "navigatesuccess"][usize::from(there)],
    );
}

/// See [`TuiNavigate::intercept`](super::TuiNavigate::intercept).
#[track_caller]
pub(super) fn intercept(dom: &mut TuiDom, signal: Option<AbortSignal>, handler: Handler) {
    let s = state(dom);
    assert!(
        s.scheduler().is_some(),
        "intercept: no App runs this document"
    );
    let asking = s.asking.as_mut();
    let Some(asking) = asking.filter(|a| Some(&a.signal) == signal.as_ref()) else {
        panic!("intercept: only in a `navigate` listener");
    };
    asking.handlers.push(handler);
}

/// Something moved `element`'s scroll offsets that was not a navigation.
pub(crate) fn note_scrolled(dom: &mut TuiDom, element: rdom_core::NodeId) {
    if let Some(state) = dom.document_data_mut::<State>()
        && let Some(loading) = &mut state.loading
    {
        loading.before.note_scrolled(element);
    }
}

/// The person types: the focus is where they want it.
pub(crate) fn note_typing(dom: &mut TuiDom) {
    let loading = |s: &State| s.loading.is_some();
    if !dom.document_data::<State>().is_some_and(loading) {
        return;
    }
    let typing = dom
        .focused()
        .is_some_and(|n| crate::node::nearest_editable_ancestor(dom, n).is_some());
    if typing
        && let Some(state) = dom.document_data_mut::<State>()
        && let Some(loading) = &mut state.loading
    {
        loading.before.note_typing();
    }
}

/// Run `click`, the app's own, not the person's.
pub(crate) fn clicked_by_code(dom: &mut TuiDom, click: impl FnOnce(&mut TuiDom)) {
    let outer = std::mem::replace(&mut state(dom).by_code, true);
    let clicked = catch_unwind(AssertUnwindSafe(|| click(dom)));
    state(dom).by_code = outer;
    if let Err(panic) = clicked {
        resume_unwind(panic);
    }
}

/// An event at the root that cannot be canceled.
pub(super) fn fire(dom: &mut TuiDom, name: &str) {
    let mut event = Event::new(name);
    event.cancelable = false;
    let root = dom.root();
    crate::tui_event::dispatch_event_to_live(dom, root, &mut event);
}
