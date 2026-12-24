//! `<img src>`: a viewer of picture files.
//!
//! Run: `cargo run -p rdom-tui --example image_files -- *.png photo.jpg`
//!
//! `←` and `→` step through the pictures. Each loads in the background;
//! the one before stays until it is there, and `alt` shows for a file that
//! is no picture, the reason beside its name.
//!
//! One screen. An app with several starts from `app.rs` and `docs/APPS.md`.

use std::cell::Cell;
use std::io;
use std::rc::Rc;

use rdom_core::ListenerOptions;
use rdom_parser::parse_into;
use rdom_tui::runtime::builtins::image::{image, status};
use rdom_tui::{App, ImageStatus, TuiDom};

const MARKUP: &str = r#"
<header><b id="name"></b> <span id="about"></span></header>
<main><img id="picture" alt="(no picture)"></main>
<footer>← → step through the pictures · Ctrl-C to exit</footer>
"#;

const CSS: &str = r#"
body, #app { height: 100vh; }
#app { display: flex; flex-direction: column; }
header, footer { padding: 0 1; }
header span, footer, main { color: #a0a0a0; }
main { flex: 1; min-height: 0; }
img { display: block; width: 100%; height: 100%; object-fit: contain; }
"#;

fn main() -> io::Result<()> {
    let files: Vec<String> = std::env::args().skip(1).collect();
    if files.is_empty() {
        eprintln!("usage: image_files PICTURE...");
        std::process::exit(2);
    }
    let mut dom = TuiDom::new();
    let page = dom.create_element("div");
    dom.set_attribute(page, "id", "app").expect("an element");
    dom.append_child(dom.root(), page).expect("a new element");
    parse_into(&mut dom, MARKUP, page).expect("the markup parses");
    let [name, about, picture] =
        ["name", "about", "picture"].map(|id| dom.get_element_by_id(id).expect("in the markup"));

    // Say what became of each picture under its name.
    for event in ["load", "error"] {
        dom.add_event_listener(picture, event, ListenerOptions::default(), move |ctx| {
            let text = match (status(ctx.dom, picture), image(ctx.dom, picture)) {
                (ImageStatus::Failed(why), _) => why.to_string(),
                (_, Some(data)) => format!("{} × {}", data.width(), data.height()),
                _ => String::new(),
            };
            ctx.dom.set_text_content(about, &text).expect("an element");
        })
        .expect("an element");
    }

    let show = move |dom: &mut TuiDom, file: &str| {
        dom.set_text_content(name, file).expect("an element");
        dom.set_text_content(about, "loading…").expect("an element");
        dom.set_attribute(picture, "src", file).expect("an element");
    };
    show(&mut dom, &files[0]);
    let at = Rc::new(Cell::new(0));
    dom.add_event_listener(
        dom.root(),
        "keydown",
        ListenerOptions::default(),
        move |ctx| {
            let step = match ctx.event.detail.as_keyboard().map(|k| k.key.as_str()) {
                Some("ArrowRight") => 1,
                Some("ArrowLeft") => files.len() - 1,
                _ => return,
            };
            at.set((at.get() + step) % files.len());
            show(ctx.dom, &files[at.get()]);
        },
    )
    .expect("the root");

    App::new(dom, rdom_css::from_css(CSS))?.run()
}
