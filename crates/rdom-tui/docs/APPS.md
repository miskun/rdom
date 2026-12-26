# Building an app

How to build a whole app with rdom: several screens, links between them, Back, forms, data that takes time to load. Read it before you write one, person or AI agent. The finished app is [`examples/app.rs`](../examples/app.rs), one file with its tests: copy its shape.

rdom has the browser's model, so an app here is a small web app: a document, a stylesheet, listeners, and a **location** (`/notes/2/edit`) that says which screen is shown.

- [The shape](#the-shape)
- [Screens and links](#screens-and-links)
- [A screen that loads](#a-screen-that-loads)
- [Going elsewhere from code](#going-elsewhere-from-code)
- [Unsaved changes](#unsaved-changes)
- [A screen that keeps updating](#a-screen-that-keeps-updating)
- [Search and filters](#search-and-filters)
- [Keys](#keys)
- [Testing](#testing)
- [Instead of this, write this](#instead-of-this-write-this)

## The shape

| Part | What it does | Knows of |
|---|---|---|
| the service | loads and saves: requests, a database, files | nothing of the page |
| the shell | the markup around the screens: links, `<main>`, a footer, dialogs | – |
| the screens | one function each: ask the service, fill `<main>` | the service, `<main>` |
| the `navigate` listener | shows the screen of the location, with one `match` | the screens |
| `main` | builds the page, runs the app | all of it |

What the app knows has one place each:

| What | Where |
|---|---|
| which screen, which item, a filter, a tab one can come back to | the location |
| what the person typed | the form fields |
| the data | the service |
| where the person was in a screen they left (scroll, focus) | rdom keeps it |

So there is no `current_screen` variable, no stack of screens and no copy of the form.

```toml
[dependencies]
rdom-tui    = "0.9"
rdom-parser = "0.6"   # screens written as markup
rdom-css    = "0.7"   # a stylesheet written as CSS
tokio       = { version = "1", features = ["rt-multi-thread", "time"] }   # if your services need it
```

## Screens and links

One `navigate` listener on the root shows every screen. It runs for a link, for code, for Back and Forward, and once at the start:

```rust
use rdom_tui::prelude::*;

/// The one place that shows a screen.
async fn show(page: DomHandle, main: NodeId) {
    page.with(|ctx| {
        let at = ctx.dom.location();
        let title = match at.segments()[..] {
            [] => "Home".to_string(),
            ["notes", id] => format!("Note {id}"),
            _ => format!("There is nothing at {at}"),
        };
        ctx.dom.set_text_content(main, &title).ok();
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let link = dom.create_element("a");
    dom.set_attribute(link, "href", "/notes/2")?;
    dom.set_text_content(link, "The second note")?;
    let main = dom.create_element("main");
    dom.append_child(root, link)?;
    dom.append_child(root, main)?;

    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        ctx.intercept(async move |page| show(page, main).await);
    })?;

    // An app has `App::new(dom, sheet)?.run()`; this one runs headless.
    let terminal = Terminal::new(TestBackend::new(40, 4))?;
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)?;
    app.draw_if_dirty()?;
    assert_eq!(app.dom().node(main).text_content(), "Home");

    app.navigate("/notes/2")?;
    assert_eq!(app.dom().node(main).text_content(), "Note 2");
    Ok(())
}
```

- `ctx.intercept(handler)` says that this app shows the destination. The handler runs once the location has changed, and may wait.
- `page.with(|ctx| …)` gives a `&mut TimerCtx<'_>`: the type for a function that you split out of it.
- Some terminals keep Alt+arrows to themselves (Terminal.app on macOS sends Option+Left as another key), so give Back a key of your own too: [Keys](#keys).
- `segments()` splits the path, so a `match` is the whole router. Always write the last arm: a location can come from the command line.
- **Lead to screens with `<a href>`**, not with a button and a click listener. Tab reaches a link, Enter and a click follow it, and a relative `href` resolves as on the web. A button is for an action: save, delete.
- Alt+Left and Alt+Right go back and forward. Back brings the scroll and the focus of the screen back. A new screen gets the focus on its `autofocus` element.
- To do something once the screen is there with its scroll and focus (scroll a selected row into view), listen to `navigatesuccess` on the root.
- `App::with_location(href)` starts at any screen: `app notes/2` on the command line, or a test.
- An `href` with another scheme (`https:`, `mailto:`) opens in the browser or its program, and no `navigate` listener needs to handle it.
- An `href` built from someone's text needs `encode_uri_component(text)`. A name that may be `..` goes into the query.

## A screen that loads

The handler is `async`: wait in it, and write what came. While it waits, the person sees the old screen or a "Loading" of yours, and the app answers keys.

```rust
use rdom_tui::prelude::*;

async fn load(id: &str) -> Result<String, String> {
    // A request, a query, …
    match id {
        "2" => Ok("Buy milk".into()),
        _ => Err(format!("There is no note {id}.")),
    }
}

async fn show(page: DomHandle, main: NodeId) {
    let at = page.with(|ctx| {
        ctx.dom.set_attribute(main, "aria-busy", "").ok();
        ctx.dom.location()
    });
    let said = match at.segments()[..] {
        ["notes", id] => load(id).await,
        _ => Err(format!("There is nothing at {at}.")),
    };
    // Reached only if the person is still here.
    page.with(|ctx| {
        ctx.dom.remove_attribute(main, "aria-busy").ok();
        let text = said.unwrap_or_else(|why| why);
        ctx.dom.set_text_content(main, &text).ok();
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let main = dom.create_element("main");
    dom.append_child(root, main)?;
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        ctx.intercept(async move |page| show(page, main).await);
    })?;

    let terminal = Terminal::new(TestBackend::new(40, 4))?;
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)?.with_location("/notes/2")?;
    app.wait_until(std::time::Duration::from_secs(5), |app| app.pending_tasks() == 0)?;
    assert_eq!(app.dom().node(main).text_content(), "Buy milk");
    Ok(())
}
```

**Leaving ends the loading.** When the person goes elsewhere, the handler is dropped at its `.await`, so a slow answer never writes into the next screen. You need no flag and no check for it. (A save goes on: [After a save](#going-elsewhere-from-code).) The handler ends when the screen is there; the scroll and the focus come back then.

Futures from tokio (`reqwest`, `sqlx`, `kube`) need the app to run inside a tokio runtime: see [With tokio](RECIPES.md#with-tokio). Work that blocks goes on a thread: [Background work](RECIPES.md#background-work) has every case.

## Going elsewhere from code

`ctx.dom.navigation()` does what a link does:

| To | Write |
|---|---|
| go to a screen | `ctx.dom.navigation().navigate("/notes/2").ok()` |
| go there in place of this screen, so that Back does not lead here: an item was deleted, a search changed | `navigate_with(href, NavigateOptions::new().replace(true))` |
| go back | `ctx.dom.navigation().back().ok()` |
| show the same screen with fresh data | `ctx.dom.navigation().reload().ok()` |

In a handler or a task the same goes inside `page.with(|ctx| …)`.

**After a save**, go `back()` to the screen the form was opened from; it is shown anew, with the saved data. When the app started at the form (`can_go_back()` says no), put the item's screen in its place with `replace(true)`.

**A save is not a load.** It runs in `ctx.spawn`, so that it goes on when the person leaves; then it must not bring them back. Take `navigation().signal()` before you spawn, and lead nowhere if it `is_aborted()` when the save is done. Disable the button meanwhile, and the form is sent once. The `submit` listener in [`examples/app.rs`](../examples/app.rs) does all three.

A redirect is a `navigate` in the `navigate` listener. The first navigation then does not happen, and leaves no entry in the history:

```rust
use rdom_tui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let signed_in = false;
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        let to = ctx.event.detail.as_navigate().expect("a navigate event");
        if !signed_in && to.destination.pathname() != "/login" {
            ctx.dom.navigation().navigate("/login").ok();
            return;
        }
        ctx.intercept(async |_page| { /* show the screen */ });
    })?;

    let terminal = Terminal::new(TestBackend::new(40, 4))?;
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)?;
    app.draw_if_dirty()?;
    assert_eq!(app.dom().location().pathname(), "/login");
    Ok(())
}
```

## Unsaved changes

`preventDefault()` in the `navigate` listener keeps the person where they are, whatever would have led away: a link, Back, code. Mark the form when it changes, ask in a dialog, and go on when they say so:

```rust
use rdom_tui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let form = dom.create_element("form");
    dom.append_child(root, form)?;
    dom.add_event_listener(form, "input", ListenerOptions::default(), move |ctx| {
        ctx.dom.set_attribute(form, "data-unsaved", "").ok();
    })?;
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        if ctx.dom.node(form).has_attribute("data-unsaved") {
            ctx.event.prevent_default();
            // Open the dialog that asks here.
            return;
        }
        ctx.intercept(async |_page| { /* show the screen */ });
    })?;

    let terminal = Terminal::new(TestBackend::new(40, 4))?;
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)?;
    app.draw_if_dirty()?;
    app.dom_mut().set_attribute(form, "data-unsaved", "")?;
    assert_eq!(app.navigate("/notes"), Err(NavigationError::Canceled));
    assert_eq!(app.dom().location().pathname(), "/");
    Ok(())
}
```

Ctrl+C leaves the app, not a screen: it fires `beforeunload` at the root, and `preventDefault()` there holds the person the same way. Ask, and quit when they say so. `ctx.app_handle().quit()` itself asks nobody. Hold only what would be lost, and let a second Ctrl+C go, so there is always a way out:

```rust,no_run
use rdom_tui::prelude::*;

fn hold_quit(dom: &mut TuiDom) -> Result<(), DomError> {
    let root = dom.root();
    dom.add_event_listener(root, "beforeunload", ListenerOptions::default(), |ctx| {
        let asked = ctx.dom.query_selector("dialog[open]").is_some();
        if !asked && ctx.dom.query_selector("form[data-unsaved]").is_some() {
            ctx.event.prevent_default();
            // Open the dialog that asks here; its button calls `ctx.app_handle().quit()`.
        }
    })?;
    Ok(())
}
```

The finished app asks in a `<dialog>` and then repeats the navigation, or quits: `holds_unsaved` and `holds_unsaved_at_quit` in [`examples/app.rs`](../examples/app.rs).

## A screen that keeps updating

The handler ends when the screen is shown, so what goes on after that (a log, a watch, a refresh) is a task of its own. `navigation().signal()` ends it when the person leaves:

```rust,no_run
use rdom_tui::prelude::*;

async fn next_line() -> Option<String> {
    None // from a channel, a socket, …
}

async fn show_log(page: DomHandle, log: NodeId) {
    page.with(|ctx| {
        let left = ctx.dom.navigation().signal();
        ctx.spawn(async move |page| {
            while let Ok(Some(line)) = left.until_aborted(next_line()).await {
                page.with(|ctx| {
                    let row = ctx.dom.create_element("div");
                    ctx.dom.append_child(log, row).ok();
                    ctx.dom.set_text_content(row, &line).ok();
                });
            }
        });
    });
}
```

## Search and filters

Keep a search in the location (`/notes?q=milk`), and Back, a start at it and a link to it all work. `replace` it as the person types, so that Back leaves the search and not one letter of it:

```rust
use rdom_tui::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let field = dom.create_element("input");
    let found = dom.create_element("p");
    dom.append_child(root, field)?;
    dom.append_child(root, found)?;

    dom.add_event_listener(field, "input", ListenerOptions::default(), move |ctx| {
        let words = ctx.dom.node(field).value().unwrap_or_default();
        let href = format!("/notes?q={}", encode_uri_component(&words));
        let options = NavigateOptions::new().replace(true);
        ctx.dom.navigation().navigate_with(&href, options).ok();
    })?;
    dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
        ctx.intercept(async move |page| {
            page.with(|ctx| {
                let words = ctx.dom.location().search_param("q").unwrap_or_default();
                // Only when it differs: the person may be typing in it.
                if ctx.dom.node(field).value().as_deref() != Some(&*words) {
                    ctx.dom.node_mut(field).set_value(&words).ok();
                }
                let said = format!("Notes with \"{words}\"");
                ctx.dom.set_text_content(found, &said).ok();
            });
        });
    })?;

    let terminal = Terminal::new(TestBackend::new(40, 4))?;
    let mut app = App::with_backend(dom, Stylesheet::new(), terminal)?
        .with_location("/notes?q=oat%20milk")?;
    app.draw_if_dirty()?;
    assert_eq!(app.dom().node(field).value().as_deref(), Some("oat milk"));
    Ok(())
}
```

Intercept each one, as here. A listener that leaves the screen as it is when only the query changes needs `navigate`'s `from`, which is `None` at the start, when nothing is shown yet.

The field stays outside what the handler replaces, so it keeps the focus and the caret. A search that asks a service waits in the handler, and the next letter ends it.

## Keys

The browser's keys work without code: Tab, Enter on a link or button, Space on a button or checkbox, arrows in a list of radio buttons, Alt+Left for Back. A key of the app's own is one `keydown` listener on the root; when the key leads to a screen, it navigates, and nothing else:

```rust,no_run
use rdom_tui::prelude::*;

fn keys(dom: &mut TuiDom) -> Result<(), DomError> {
    let root = dom.root();
    dom.add_event_listener(root, "keydown", ListenerOptions::default(), |ctx| {
        let Some(key) = ctx.event.detail.as_keyboard().map(|k| k.key.clone()) else {
            return;
        };
        // Not while the person types in a field.
        let tag = ctx.event.target.and_then(|n| ctx.dom.node(n).tag_name().map(str::to_owned));
        if matches!(tag.as_deref(), Some("input" | "textarea" | "select")) {
            return;
        }
        // Nor under a dialog: Escape closes that.
        if ctx.dom.query_selector("dialog[open]").is_some() {
            return;
        }
        let mut navigation = ctx.dom.navigation();
        match &*key {
            "Escape" => navigation.back().ok(),
            "s" => navigation.navigate("/settings").ok(),
            _ => return,
        };
        ctx.event.prevent_default();
    })?;
    Ok(())
}
```

Ctrl+C is no `keydown`: with a selection it copies, else it quits ([Unsaved changes](#unsaved-changes)). A modifier pressed alone comes only when the app asks with `App::with_modifier_keys(true)`, and only from some terminals: show shortcuts while Ctrl is held, but never hide the only way to something behind it.

`prevent_default()` says that the key is used. Without it Escape would also close the dialog that a held-back navigation just opened.

## Testing

Drive the app as a person does, headless, and look at the page. Each screen has a location, so a test starts where it needs to:

- `App::with_backend(page, sheet, terminal)?.with_location("/notes/2")?` for the start, with a `TestBackend`;
- `app.handle_event(…)` for a key or a click, `app.navigate(href)` where the way there does not matter;
- `app.wait_until(limit, |app| app.pending_tasks() == 0)` until nothing loads: never a sleep;
- `app.dom()` for what is shown, `app.dom().location()` for where it is; `app.terminal().buffer().cell(x, y)` for what was painted, after `app.draw_if_dirty()?`.

The key and mouse events are crossterm's, which rdom-tui exports in the version it takes: `use rdom_tui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};`. If your services use tokio, enter a runtime around each `handle_event` and `wait_until`, as `main` does around `run`: the `Person` in `examples/app.rs` does it, and is a helper worth copying.

Four tests are worth having in every app, and `examples/app.rs` has them: it starts at each screen; Back returns to the place; a screen left while it loads never shows; unsaved changes hold the person.

## Instead of this, write this

| Instead of | Why not | Write |
|---|---|---|
| `enum Screen` and a `current` variable | a second truth beside the location; Back, links and starting there need code each | the location and one `match` |
| a `Vec<Screen>` pushed and popped | loses scroll, focus and Forward | `navigation().back()` |
| a button whose click shows a screen | not a link: no history, no `href` | `<a href>` |
| filling `<main>` from several listeners | screens drawn over each other | `navigate(href)`, and the one listener fills it |
| all screens in the document, shown and hidden | stale data, and hidden fields in forms and queries | fill `<main>` for each |
| a "still on this screen?" check after a wait | forgotten once | nothing: the handler is dropped |
| a spawned save that navigates when done, whatever happened | pulls the person off the screen they went to | check `navigation().signal()`, taken before |
| a spawned task that loads a screen | outlives the screen | wait in the handler |
| `set_interval` that never ends for a live screen | runs on every screen | a task with `navigation().signal()` |
| a router crate, or a table of routes | a `match` checks and reads better | `match at.segments()[..]` |
| `format!("<p>{text}</p>")` with someone's text | their `<` becomes markup | `set_text_content` |

An app with one screen needs none of this: no `navigate` listener, no location.
