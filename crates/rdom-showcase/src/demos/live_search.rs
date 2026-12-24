//! Search as you type — slow work beside the app: every key starts a search
//! that takes a while and ends the one before, whose answer nobody wants.
//!
//! `ctx.spawn` waits for the search in the `input` listener, an
//! `AbortSignal` ends it, and the DOM shows each state: searching, found,
//! failed (type a digit). The app answers keys all along. The chapter "Background work" of rdom-tui's recipes
//! explains the pattern, and its `background_work` example is this with
//! tokio.

use std::cell::RefCell;
use std::io;
use std::time::Duration;

use rdom_parser::parse_into;
use rdom_tui::{
    AbortController, App, ListenerOptions, NodeId, Stylesheet, TuiAccessors, TuiDom, TuiTimers,
};

use crate::{Category, Demo, Source};

pub const MARKUP: &str = r#"<div class="live-search">
  <h1>Search as you type</h1>
  <p>Every answer takes 0.6 s; a new key ends the search before. A digit makes it fail.</p>
  <input class="query" type="search" placeholder="a planet or a moon">
  <p class="status" role="status">Type to search.</p>
  <ul class="found"></ul>
</div>"#;

pub const CSS: &str = r#"
.live-search { padding: 1 2; }
.live-search h1 { color: rgb(180, 220, 255); font-weight: bold; }
.live-search .query { width: 30; margin-top: 1; }
.live-search .status { margin: 1 0 0; color: rgb(160, 175, 195); }
.live-search .status[aria-busy] { color: rgb(240, 200, 110); }
.live-search .status.failed { color: rgb(255, 120, 110); }
.live-search .found { margin: 0; }
"#;

const NAMES: [&str; 20] = [
    "Mercury",
    "Venus",
    "Earth",
    "Mars",
    "Jupiter",
    "Saturn",
    "Uranus",
    "Neptune",
    "Moon",
    "Phobos",
    "Deimos",
    "Io",
    "Europa",
    "Ganymede",
    "Callisto",
    "Titan",
    "Enceladus",
    "Miranda",
    "Triton",
    "Charon",
];

/// A service that answers late. A thread stands in for it, and a channel
/// makes its answer something to wait for.
async fn search(query: String) -> Result<Vec<&'static str>, String> {
    let (answer, answered) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(600));
        let query = query.to_lowercase();
        let found = NAMES.iter().filter(|n| n.to_lowercase().contains(&query));
        // Not an error: whoever asked may have gone on.
        let _ = answer.send(match query.contains(|c: char| c.is_ascii_digit()) {
            true => Err("names have no digits".to_string()),
            false => Ok(found.copied().collect()),
        });
    });
    answered.await.unwrap_or_else(|_| Err("no answer".into()))
}

pub fn build(dom: &mut TuiDom) -> NodeId {
    let host = dom.create_element("div");
    parse_into(dom, MARKUP, host).expect("the demo's markup parses");
    let find = |class: &str| {
        dom.query_selector_in(host, class)
            .expect("a valid selector")
            .expect("in the markup")
    };
    let (field, status, list) = (find(".query"), find(".status"), find(".found"));

    let newest = RefCell::new(AbortController::new());
    dom.add_event_listener(field, "input", ListenerOptions::default(), move |ctx| {
        // Whatever still runs is out of date.
        let controller = AbortController::new();
        newest.replace(controller.clone()).abort();
        let signal = controller.signal();

        show(ctx.dom, list, &[]);
        let query = ctx.dom.node(field).value().unwrap_or_default();
        if query.is_empty() {
            return say(ctx.dom, status, "", "Type to search.");
        }
        say(ctx.dom, status, "", &format!("Searching for {query:?} …"));
        ctx.dom.set_attribute(status, "aria-busy", "true").ok();

        ctx.spawn(async move |page| {
            // Aborted: a newer search has the page now.
            let Ok(answer) = signal.until_aborted(search(query)).await else {
                return;
            };
            page.with(|ctx| match answer {
                Ok(found) => {
                    say(ctx.dom, status, "", &format!("{} found.", found.len()));
                    show(ctx.dom, list, &found);
                }
                Err(why) => say(ctx.dom, status, "failed", &format!("Failed: {why}.")),
            });
        });
    })
    .expect("the field is in the document");
    host
}

/// Say how the search is going. The page may have gone with its demo
/// meanwhile: then there is nobody to tell.
fn say(dom: &mut TuiDom, status: NodeId, class: &str, text: &str) {
    dom.remove_attribute(status, "aria-busy").ok();
    dom.set_attribute(status, "class", &format!("status {class}"))
        .ok();
    dom.set_text_content(status, text).ok();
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

pub fn stylesheet() -> Stylesheet {
    rdom_css::from_css(CSS)
}

pub fn run_standalone() -> io::Result<()> {
    let mut dom: TuiDom = TuiDom::new();
    let root = dom.root();
    let demo_root = build(&mut dom);
    dom.append_child(root, demo_root).unwrap();
    App::new(dom, stylesheet())?.run()
}

pub struct LiveSearch;

impl Demo for LiveSearch {
    fn slug(&self) -> &'static str {
        "events/live-search"
    }

    fn title(&self) -> &'static str {
        "Search as you type"
    }

    fn category(&self) -> Category {
        Category::Events
    }

    fn build(&self, dom: &mut TuiDom) -> NodeId {
        build(dom)
    }

    fn stylesheet(&self) -> Stylesheet {
        stylesheet()
    }

    fn source(&self) -> Source {
        Source {
            markup: MARKUP,
            css: CSS,
        }
    }
}
