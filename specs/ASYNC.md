# ASYNC — waiting without stopping the app

**Status:** proposed (2026-12-23), for review. No code yet. Target: 0.8.0.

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
  outside a turn of the task, and inside another `with`.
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
   tiles use (Unix). Elsewhere the tick rate still bounds it. Such a wake is not a tick.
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

## Phases

1. **The loop**: wake at once, checkpoint after each input event, `app_handle()`.
2. **`AbortSignal`**, in rdom-core.
3. **`spawn`**, with a tokio test as a dev-dependency only.
4. **Around it**: a recipe each for a request, a thread, a delay and a cancelled search; a showcase page; `rdom-capture`
   waits for tasks up to a limit and reports those that did not end.

**Done when:** a thread's result is on screen in under 10 ms with the default tick rate; keys are answered while a
hundred tasks wait; an app without tasks allocates and wakes no more than today; every attack above has a test.
`AppHandle`, timers and existing listeners keep their signatures.

**To confirm in review:** `spawn` as the name, over `spawn_local`; and `with` that panics on misuse, with `try_with` beside
it, over a `with` that always returns a `Result`.
