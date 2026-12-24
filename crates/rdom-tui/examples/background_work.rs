//! Slow work beside the app: a search as you type over an `async` service,
//! and a computation on a thread. The app answers keys all along.
//!
//! - The search is `async`, so the `input` listener waits for it with
//!   `ctx.spawn`. An `AbortSignal` ends it when a newer one starts or its
//!   time is up. The page shows each state: searching, found, failed (type a
//!   digit), too late (type `slow`).
//! - The computation blocks, so a thread does it and hands the result over
//!   with `AppHandle::inject`.
//!
//! The recipes' chapter "Background work" (`docs/RECIPES.md`) says which to
//! use when. The runtime here is tokio, as an app that talks to a service has
//! one anyway; rdom needs none.
//!
//! Run: `cargo run -p rdom-tui --example background_work`
//!
//! One screen. An app with several starts from `app.rs` and `docs/APPS.md`.

use std::cell::RefCell;
use std::io;
use std::time::Duration;

use rdom_parser::parse_into;
use rdom_tui::prelude::*;

const MARKUP: &str = r#"<div class="page">
  <h1>Background work</h1>
  <label for="query">Search planets and moons</label>
  <input id="query" type="search" autofocus>
  <p id="status" role="status">Type to search. Ctrl-C: quit</p>
  <ul id="found"></ul>
  <button id="count">Count the primes below 20 million</button>
  <p id="primes"></p>
</div>"#;

const CSS: &str = r#"
.page { padding: 1 2; }
h1 { color: rgb(180, 220, 255); font-weight: bold; }
#query { display: block; width: 30; }
#status { margin: 1 0; color: rgb(160, 175, 195); }
#status[aria-busy] { color: rgb(240, 200, 110); }
#found { margin: 0 0 1; min-height: 4; }
"#;

const NAMES: [&str; 12] = [
    "Mercury", "Venus", "Earth", "Mars", "Jupiter", "Saturn", "Uranus", "Neptune", "Moon", "Titan",
    "Triton", "Europa",
];

/// The service: in a real app, a request or a query.
async fn search(query: &str) -> Result<Vec<&'static str>, String> {
    let late = if query == "slow" { 60 } else { 1 };
    tokio::time::sleep(Duration::from_millis(400) * late).await;
    if query.contains(|c: char| c.is_ascii_digit()) {
        return Err("names have no digits".into());
    }
    let query = query.to_lowercase();
    let mut names = NAMES.to_vec();
    names.retain(|n| n.to_lowercase().contains(&query));
    Ok(names)
}

fn count_primes(below: usize) -> usize {
    let mut composite = vec![false; below];
    (2..below)
        .filter(|&n| {
            if !composite[n] {
                (n * n..below).step_by(n).for_each(|m| composite[m] = true);
            }
            !composite[n]
        })
        .count()
}

#[tokio::main]
async fn main() -> io::Result<()> {
    let mut dom = TuiDom::new();
    let root = dom.root();
    parse_into(&mut dom, MARKUP, root).expect("the markup parses");
    let by_id = |id: &str| dom.get_element_by_id(id).expect("in the markup");
    let (field, status, list) = (by_id("query"), by_id("status"), by_id("found"));
    let (button, primes) = (by_id("count"), by_id("primes"));

    let newest = RefCell::new(AbortController::new());
    dom.add_event_listener(field, "input", ListenerOptions::default(), move |ctx| {
        // The search before is out of date; this one has five seconds.
        let controller = AbortController::new();
        newest.replace(controller.clone()).abort();
        let signal = AbortSignal::any([controller.signal(), ctx.abort_timeout(5_000)]);

        let query = ctx.dom.node(field).value().unwrap_or_default();
        ctx.dom.set_attribute(status, "aria-busy", "true").ok();
        ctx.dom.set_text_content(status, "Searching …").ok();

        ctx.spawn(async move |page| {
            let answer = signal.until_aborted(search(&query)).await;
            page.with(|ctx| {
                let said = match answer {
                    Ok(Ok(found)) => {
                        show(ctx.dom, list, &found);
                        format!("{} found", found.len())
                    }
                    Ok(Err(why)) => format!("Failed: {why}"),
                    Err(AbortError::TimedOut) => "No answer in 5 seconds".into(),
                    // A newer search has the page now.
                    Err(_) => return,
                };
                ctx.dom.remove_attribute(status, "aria-busy").ok();
                ctx.dom.set_text_content(status, &said).ok();
            });
        });
    })
    .expect("the field is in the document");

    dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
        ctx.dom.set_text_content(primes, "Counting …").ok();
        let app = ctx.app_handle();
        std::thread::spawn(move || {
            let count = count_primes(20_000_000);
            app.inject(move |ctx| {
                ctx.dom.set_text_content(primes, &count.to_string()).ok();
            });
        });
    })
    .expect("the button is in the document");

    App::new(dom, rdom_css::from_css(CSS))?.run()
}

fn show(dom: &mut TuiDom, list: NodeId, found: &[&str]) {
    if dom.clear_children(list).is_err() {
        return;
    }
    for name in found {
        let item = dom.create_element("li");
        let text = dom.create_text_node(name);
        dom.append_child(item, text).ok();
        dom.append_child(list, item).ok();
    }
}
