# ASYNC — waiting without stopping the app

**Status:** all phases built (2026-12-24); ships in 0.8.0.

**Goal:** a listener starts something slow, the app stays alive, and the result reaches the DOM, as an `async` function
does in a browser.

## What belongs here

rdom supplies what the *browser* supplies to script. What the *language* supplies comes from Rust.

| On the web | Comes from | In rdom |
|---|---|---|
| `Promise`, `async` / `await` | JavaScript | Rust's `Future`, `async` / `.await`; nothing of ours |
| Running a promise's reactions on the page's thread | the browser (HTML §8.1.7) | **`spawn`**, new |
| "In parallel … queue a task" (HTML §8.1.7) | the browser | `AppHandle::inject`; **wakes the loop at once**, new |
| Microtask checkpoint after each task | the browser | there for timers; **after each input event too**, new |
| `AbortSignal`: reason, abort steps, `any()`, `timeout()` (DOM §3) | the browser | a flag today; **the rest**, new |
| `fetch`, files, sockets | the browser | the app's crates, as for `<img src>` over the network |

**Out, for good:** loaders, suspense, retries, caches, state stores, task groups, a task tied to an element's life. The
platform has none of them; a library can build each on the above. rdom also ships no async runtime, and picks none.

## Use

```rust
// A search box: each key starts a search and ends the one before.
let current = Rc::new(RefCell::new(AbortController::new()));
dom.add_event_listener(field, "input", ListenerOptions::default(), move |ctx| {
    let controller = AbortController::new();
    current.replace(controller.clone()).abort();
    let signal = controller.signal();
    let query = input::value(ctx.dom, field);
    ctx.spawn(async move |page| {
        page.with(|ctx| ctx.dom.set_attribute(list, "aria-busy", "true").ok());
        // `search` is the app's: reqwest, a database, kubectl …
        let Ok(found) = signal.until_aborted(search(query)).await else { return };
        page.with(|ctx| show(ctx.dom, list, found));
    });
});
```

Without an async runtime, a thread does it, today's way:

```rust
let app = ctx.app_handle();
std::thread::spawn(move || {
    let rows = read_big_file();
    app.inject(move |ctx| show(ctx.dom, list, rows));
});
```

## API

- **`spawn(f)`** on `TuiTimers` (listeners), `TimerCtx` and `AppContext`; `f: AsyncFnOnce(DomHandle) + 'static`, not
  `Send`. The name and meaning are `wasm_bindgen_futures::spawn_local`'s, Rust's futures on a browser's event loop. It
  returns nothing: a result goes to the DOM or through a channel.
- **`DomHandle::with(|ctx| …)`** gives a `TimerCtx`, the DOM and the timers, between two waits. The borrow cannot be held
  across an `.await`, so nobody holds a DOM that changed meanwhile. `try_with` answers an error where `with` panics:
  outside a turn of a task, and inside another `with`.
- **`app_handle()`** on the same three contexts. Today a listener added before the `App` exists has no way to one.
- **`AbortSignal`** (rdom-core, no runtime needed): `reason()`, `on_abort(FnOnce())`, `any([…])`, and
  `until_aborted(future) -> Result<T, AbortError>`, which drops the future when the signal fires. That is what `fetch`
  does with its `signal`. `AbortController::abort_with(reason)`. `AbortError` is open: `Aborted`, `TimedOut`.
- **`abort_timeout(ms) -> AbortSignal`** on the contexts: `AbortSignal.timeout()`, on the App's clock.
- **`App::pending_tasks()`**: how many have not ended, for tests and capture.

Awaiting a delay needs no addition: `set_timeout` that completes a oneshot channel, as `new Promise(r => setTimeout(r, ms))`
on the web. It becomes a recipe. `tokio::time::sleep` works too, but not on a test's virtual clock.

## Rules

1. **First turn at the next microtask checkpoint**, after the listeners of the event. JavaScript runs an `async` function
   up to its first `await` at once; here the listener still holds the DOM. `prevent_default` belongs before `spawn`. A
   divergence, as in `spawn_local`.
2. **Woken on the app's thread by another callback: a microtask. Woken by another thread: a task**, with a microtask
   checkpoint after it. Woken during its own turn: the loop's next round, so a future that yields in a loop cannot
   freeze the app.
3. **The loop wakes at once** for a task, `inject`, `request_redraw` and `quit`, through the pipe that finished image
   tiles use (Unix). Elsewhere the tick rate still bounds it. Such a wake is not a tick, and draws at most one frame per
   animation frame.
4. **An element that went away cancels nothing**, as on the web. Its `NodeId` is an error, never another element.
5. **A panic in a task is a panic in a listener:** the terminal is restored and `App::run` unwinds. A failure is a
   `Result` the app handles, so there is no `unhandledrejection`.
6. **Leaving drops the tasks that are left**, as closing a page does, after the terminal is restored.
7. **Under `App::advance`** woken tasks run at defined points: after timers, before the frame. A wake by another thread
   marks a recording `unreplayable`, as `inject` does.

**Runtimes.** A future that needs tokio finds it when the app runs inside one: `#[tokio::main]` as it is, or
`let _in = runtime.enter()`. A `current_thread` runtime does not work: `App::run` holds the thread that would drive it.

## How the DOM gets into a task

A paused future cannot keep `&mut TuiDom`, and rdom-tui forbids `unsafe`. For a turn, the App swaps its DOM into a cell
the handles share, and a guard swaps it back, also on a panic. Tried 2026-12-23 in a small program without `unsafe`: a
tokio future and a plain thread each changed the DOM after a wait, a panic gave the DOM back, and dropping a task dropped
what it waited for. The swap cost 41 ns a turn on a busy machine.

## Making it the way people write it

App developers, and the agents that write for them, copy the first pattern they find. Today that is the wrong one: the
main-loop example in rdom-tui's README says to "drain background channels" in the tick handler, which is polling. The
recipes say nothing. So each phase ships its docs in the same commit, inside the published crate, where an agent reading
the dependency's source finds them.

- **One rule for choosing**, in the same words in rdom-tui's README, the crate docs and the recipe:

  | The work | Use |
  |---|---|
  | is `async` (a request, a query, a channel) | `ctx.spawn` |
  | blocks (a big file, heavy computing) | a thread, then `inject` |
  | sends results for as long as the app runs | one `spawn` that loops over a channel |
  | is only "later" or "every so often" | `set_timeout`, `set_interval` |
  | is replaced by newer work | the above, with an `AbortSignal` |

- **A recipe chapter, "Background work"**, with a complete snippet for each row, compiled as a doctest: loading and error
  states included, as that is where hand-written code gets messy.
- **"Instead of this, write this"**, in that chapter: a sleep or `block_on` in a listener (the app freezes); polling a
  `Mutex` or a channel from the tick handler or an interval (late, and busy when idle); an own runtime loop around the `App`; a
  "cancelled" flag checked by hand; a `NodeId` used after a wait without handling that it is gone.
- **The item's own docs lead there**: `spawn`, `inject`, `app_handle`, `with_tick_handler`, `set_interval` and `AbortSignal` each say
  when to use another one, and link the chapter. An agent often sees only these.
- **One runnable example** in rdom-tui, `background_work`: a search with loading, error and cancel over an async
  service, and a thread that hands its result over.
- **Everything we ship uses it.** Every example, demo, README snippet and integration test that waits for something does it
  the way the table says; one with nothing to wait for stays plain. Unit tests of the loop, the timers and the wake keep
  using the parts directly, as those are what they test. Found on 2026-12-24, to change with the phase that makes it
  possible:
  - `rdom-tui/README.md`, the main-loop example: drains channels in the tick handler. The first thing people copy.
  - `rdom-showcase/src/demo_sheet.rs`: `inject` and an `Arc<Mutex>` from the app's own thread, only because a listener
    cannot change stylesheets. A `spawn` alone does not mend it: `TimerCtx` cannot either, so
    phase 1 decides how a listener changes a stylesheet, as `document.adoptedStyleSheets` lets a script do.
  - `rdom-showcase/src/demos/acid/mod.rs`: an `inject` inside an `inject`, to run after the next frame;
    `request_animation_frame` is the web's way.
  - `rdom-tui/tests/integration/image_src.rs`: sleeps and draws in loops until a picture has loaded. Tests of apps need
    one shared way to run an `App` until its work is done.
  - Nothing shipped shows a thread, a request, or an `AbortSignal` that ends slow work.

## Invariants, and what must not break them

1. The App has its DOM whenever none of its tasks has a turn.
2. No wake is lost, and one that comes too late does nothing.
3. A task has one turn at a time and none after it ends.
4. The terminal is restored before any code of a dropped task runs.

**Attacks and races**, each a test: a wake between the poll and the store of the task; a thousand wakes in one round; a
wake after the task ended, and after the App did; `spawn` inside a turn; `with` inside `with`, and in a listener that a
`with` dispatched to; a handle kept past its task; `with` in a `Drop` while leaving; a panic in a turn, and in a `Drop`
after one; an abort during its own `on_abort`; a task that aborts itself; `any` of signals already aborted; a future that
always yields, while keys arrive; two Apps on one thread; a suspend during a wait.

**Found in review (2026-12-24), each with a test:** `wait_until` parked on the thread's own wake, which app code that
blocks uses up; a panic in one task lost the turns of the others woken with it; an aborted `any` stayed on its other
sources; a thread's wake of a task already queued was not marked in a recording; a storm of redraws drew every one;
`wait_until` held ticks back beside a busy task.

## Phases

1. **The loop**: wake at once, checkpoint after each input event, `app_handle()`.
2. **`AbortSignal`**, in rdom-core.
3. **`spawn`**, with a tokio test as a dev-dependency only.
4. **Around it**: the rest of the recipe chapter, the example, a showcase page; `rdom-capture` waits for tasks up to a
   limit and reports those that did not end.

**Done when:** a thread's result is on screen in under 10 ms with the default tick rate; keys are answered while a
hundred tasks wait; an app without tasks allocates and wakes no more than today; every attack above has a test;
and a fresh agent, given only the published crate and "search an API as the user types", writes it with `spawn` and an
`AbortSignal`, without a loop, flag or poll of its own.
`AppHandle`, timers and existing listeners keep their signatures.

**To confirm in review:** `spawn` as the name, over `spawn_local`; and `with` that panics on misuse, with `try_with` beside
it, over a `with` that always returns a `Result`.
