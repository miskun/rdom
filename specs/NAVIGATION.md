# NAVIGATION — location, history and links

**Status:** designed 2026-12-24, for 0.9.0.

**Goal:** `<a href="/pods/nginx">` opens a screen, Back returns to it as it was, an app starts at any location, and
leaving a screen ends its loading. An app needs no "current screen" variable and no history of its own.

## Use

```rust
// One listener shows every screen: for a link, for `navigate`, for Back, and at the start.
dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
    ctx.intercept(async move |page| show(page, main).await);
})?;

async fn show(page: DomHandle, main: NodeId) {
    let at = page.with(|ctx| ctx.dom.location());
    match at.segments()[..] {
        [] | ["pods"] => pods(page, main).await,
        ["pods", name] => pod(page, main, name).await,
        _ => page.with(|ctx| not_found(ctx.dom, main)),
    }
}

App::new(dom, sheet)?.with_location("/pods/nginx")?.run()
```

Everywhere else there are links, and `ctx.dom.navigation().navigate("/pods").ok()`.

## API

The web's Navigation API (HTML §7.2.7), which every browser has. `history.pushState`, `popstate` and `hashchange` are
left out: a second way to do the same.

- **`Location`** (rdom-core): `href()`, `pathname()`, `search()`, `hash()`, `segments()` (percent-decoded),
  `search_param(name)`, `join(href)`. `encode_uri_component(text)` for a name put into one.
- **`ctx.dom.location()`**: where the app is.
- **`ctx.dom.navigation()`**: `navigate(href)`, `navigate_with(href, NavigateOptions)` (`replace`, `state`), `reload()`,
  `back()`, `forward()`, `traverse_to(key)`, `can_go_back()`, `can_go_forward()`, `entries()`, `current_entry()`,
  `set_state(value)`, and `signal()`, the current screen's. Those that navigate answer a `Result`: `Canceled`,
  `NoEntry`, `InvalidUrl`, `TooManyRedirects`.
- **`navigate` event** at the root, cancelable: `event.detail.as_navigate()` has `destination`, `from` (`None` at the start, when no
  screen is there yet), `key` (of the entry a
  traversal goes to), `navigation_type`, `hash_change`, `user_initiated`, `signal`.
- **`ctx.intercept(async |page| …)`** in its listener: the handler that shows the screen, run once the location changed.
- **Events after it**, at the root: `currententrychange`, `navigatesuccess`, `navigateerror`.
- **`App::with_location(href)?`**, as it may come from the command line; **`App::navigate(href)`** for headless drivers.
- **`:target`, `:target-within`** match the element the fragment names.

## Rules

1. **A navigation is one step.** `navigate` fires; a listener may cancel it, and then nothing changed: location, entries,
   the screen, its loading. Otherwise the location and the entry change together, then the handlers start, at the next
   microtask checkpoint and so before the next frame.
2. **The start is a navigation**, a `replace` of the first entry, before the first frame. On the web the browser loads
   the page; here nobody would, and an app would need a second place that shows a screen. (Divergence.) Whatever drives
   the `App` first runs it, once.
3. **A navigation that nobody intercepts changes the location and nothing else.** The screen, its handler and its signal
   stay. That is how `?q=` follows a search field: the listener returns where only the query differs from
   `from`. Not from the current location: at the start the two are the same, and nothing would be shown.
4. **An intercepted one is a new screen, and ends the work of the last**: it aborts its `signal` and drops its handler
   where it waits; the turn it has right now, if it is the one navigating, runs to its end. The signal lives as long as
   the screen, not only until the handler ends as on the web, so work `spawn`ed for a screen ends with it.
   (Divergence: on the web a handler that was left goes on and writes late.)
5. **A handler ends when its screen is shown.** What goes on after that, a log or a watch, is `spawn`ed with
   `navigation().signal()`; a handler that never ends never gets to rule 9.
6. **A change of the fragment alone is no new screen**, so `intercept` does nothing for it: it scrolls to the element,
   and sets `:target`. An empty fragment, or `#top`, clears it and scrolls nothing: the page itself never scrolls here,
   and of several scrollers none is "the page". (Divergence: on the web each listener has to check `hashChange`.)
7. **What a navigation does to the history.** The same URL again replaces its entry, as on the web, so a link to where
   one is reloads it. `navigate` in a `navigate` listener is a redirect: it
   runs once all listeners have, since a listener that runs is not called again and an app has one; the first one answers
   `Canceled`, and the redirect replaces where that would have. One in a handler replaces the entry of the
   screen that was not shown yet, as on the web during a page's load; so Back never lands on a redirect.
8. **Redirects end:** twenty from listener to listener, or a hundred navigations in one round of the loop, is `TooManyRedirects`.
9. **When the handlers have ended**, or at once without any. A screen whose styles are not known yet (the first frame, a
   new `<style>`, a stylesheet its handler pushed) waits for the next frame, which applies them first:
   - A traversal puts back the scroll offsets and the focus of when the entry was left: by element where it is still
     there, else by `id`, and a link by its `href`.
   - Anything else scrolls to the fragment's element, if there is one, and focuses it if it can have focus. An element
     that scrolls and had all its children replaced starts at its top.
   - A new `[autofocus]` element gets the focus. Without one, focus on an element that is still there stays.
     (Divergence: the web resets it to the body.)
   - What the person or the handler scrolled or focused meanwhile stays, and so does the focus of a field they type in. A screen left before this keeps what its entry
     had saved.
   - `navigatesuccess` fires. A navigation that was left before gets `navigateerror`.
10. **Links.** An `href` without a scheme is in the app, resolved against the location. The schemes that open in the
    system today still do, from a link and from `navigate`, and no event fires. Any other scheme (`javascript:`, the
    app's own) is `InvalidUrl` and a link with it does nothing; an app handles its own on `click`. So is `//host`.
11. **Only links with a scheme reach the terminal** as OSC 8: it cannot open `/pods`.
12. **Alt+Left and Alt+Right** go back and forward, after the app's listeners and text editing. Without an entry there
    they do what they did before.
13. **Fifty entries**, as in Chromium; the oldest goes first.
14. **A DOM no `App` runs** has a location and a history; `intercept` panics there, as `spawn` does.

## URL parsing

`Location` follows the URL Standard's parser for a path, query and fragment against a base with a special scheme: strips
C0 and space at the ends, drops tabs and newlines, `\` is `/`, dot segments also as `%2e`, never above the root, and each
part's own percent-encode set. Tested with the cases of the web platform's `urltestdata.json` that fall in it. The `url`
crate would bring some twenty more, and rdom-core has none.

## Invariants

1. The location is always the current entry's.
2. A canceled navigation changes nothing.
3. Once an intercepted navigation has committed, no handler of an earlier one gets another turn.
4. No borrow of the navigation's state is held while code of the app runs.

**Attacks and races**, each a test: `navigate` in `navigate`, in `currententrychange`, in the handler, and forever, in listeners
and between two handlers; a redirect at the start, then Back; Back twice before the screen is there; the person scrolls
or tabs meanwhile; a stylesheet pushed by the handler; Back
while a screen loads; a handler that ends in its first turn; one that never ends; one that panics; `prevent_default` with
`intercept`; two listeners that intercept; Back at the first entry; a traversal to an entry that was cut off; an entry's
focused element gone, or its `id` taken by another kind of element; a scroll offset past the new end; navigating before
the first frame; a DOM without an App; an `href` of control characters, `..`, `%2e%2e`, `//host`, `a:b`, invalid percent
codes; sixty entries; a focus listener that navigates while Back restores; a location written during that; typing
meanwhile; an `autofocus` that is hidden; a scroller that a stylesheet of the screen makes one; a removed element's `id` as fragment; a burst of injections; a hundred navigations before there is an App; a
document that outlives its App; junk hrefs.

## The pattern, everywhere

An agent copies the first pattern it finds, so what ships has only this one.

- **`crates/rdom-tui/docs/APPS.md`, "Building an app"**: from an empty project to a finished app, every snippet a doctest.
- **`examples/app.rs`**, the guide's finished app: list, detail, edit form, settings; and its tests.
- **Moved to it**: the showcase's sidebar and `--demo`, the acid example's pager.
- **Stay plain**, with a line that points to the guide: the examples with one screen. Also plain: the showcase's sidebar
  rows are treeitems and no links, as a tree is one Tab stop; the demos, each one screen; `scroll_live_style` switches a
  style, `tree_nav` opens a branch, `live_search` replaces its results, `image_files` steps through pictures: nobody goes
  Back to those.
- `CLAUDE.md` holds the rule, beside "Work That Waits".

**Done when**, beyond the tests: a fresh agent given only the published crate and "build an app with a list, a detail
screen and settings" uses links, `navigate` and `intercept`, with no router, history or "current screen" of its own.

## Not in 0.9

Route patterns (a `match` on `segments()` does), form submission as navigation, `:visited`, the mouse's back and forward
buttons, history kept between runs, `navigate`'s `info`, `precommitHandler` and the transition object.
