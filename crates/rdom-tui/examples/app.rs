//! A whole app: a list, a note, a form to edit it, settings. The guide
//! `docs/APPS.md` builds it step by step; copy its shape for your own.
//!
//! - **Every screen has a location** (`/notes/2/edit`), and one `navigate`
//!   listener shows them all: for a link, for code, for Back, and at the
//!   start. There is no "current screen" variable and no history here.
//! - **Links lead from screen to screen.** Tab reaches them, Enter and a
//!   click follow them, and Back brings the scroll and the focus back.
//! - **Loading ends with its screen.** Leave a note while it loads, and it
//!   never writes into the next one.
//! - **Unsaved changes hold the person**, whatever would lead away.
//!
//! Its tests, at the end, are a model too: each drives the app as a person
//! does, headless.
//!
//! Run: `cargo run -p rdom-tui --example app`, or at any screen:
//! `cargo run -p rdom-tui --example app -- /notes/2`

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use rdom_parser::{NodeMutHtml, parse_into};
use rdom_tui::prelude::*;
use rdom_tui::runtime::builtins::dialog;

// ── The frame around the screens ────────────────────────────────────

const SHELL: &str = r#"<div class="shell">
  <nav><a href="/">Notes</a> <a href="/settings">Settings</a></nav>
  <main></main>
  <footer>Tab: next · Enter: open · Esc: back · Ctrl+C: quit</footer>
  <dialog id="unsaved">
    <p>Leave without saving?</p>
    <button id="leave">Leave</button> <button id="stay" autofocus>Stay</button>
  </dialog>
</div>"#;

const CSS: &str = r#"
.shell { display: flex; flex-direction: column; height: 100%; padding: 0 1; }
nav { margin-bottom: 1; }
nav [aria-current] { font-weight: bold; text-decoration: none; }
main { flex: 1; overflow: auto; }
main[aria-busy] { opacity: 0.5; }
h1 { font-weight: bold; }
.error { color: rgb(240, 120, 110); }
footer { color: GrayText; }
label { display: block; }
input[name=title], textarea { display: block; width: 40; }
textarea { height: 4; }
"#;

/// The app's page. `main` and the tests put it on the screen.
fn page(notes: Notes) -> TuiDom {
    let mut dom = TuiDom::new();
    let root = dom.root();
    parse_into(&mut dom, SHELL, root).expect("the shell parses");
    let main = find(&dom, "main").expect("in the shell");
    let screens = Screens { notes, main };

    // The one place that shows a screen.
    listen(&mut dom, root, "navigate", move |ctx| {
        if holds_unsaved(ctx) {
            return;
        }
        let screens = screens.clone();
        ctx.intercept(async move |page| screens.show(page).await);
    });
    // Ctrl+C.
    listen(&mut dom, root, "beforeunload", holds_unsaved_at_quit);
    listen(&mut dom, root, "keydown", |ctx| {
        let key = ctx.event.detail.as_keyboard().map(|k| k.key.clone());
        if key.as_deref() == Some("Escape") && find(ctx.dom, "dialog[open]").is_none() {
            // The key is used: it is not to close the dialog this may open.
            ctx.event.prevent_default();
            ctx.dom.navigation().back().ok();
        }
    });
    let stay = find(&dom, "#stay").expect("in the shell");
    listen(&mut dom, stay, "click", |ctx| {
        close_unsaved(ctx.dom);
    });
    dom
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // For the services below. rdom itself needs no runtime.
    let runtime = tokio::runtime::Runtime::new()?;
    let _in = runtime.enter();

    let start = std::env::args().nth(1).unwrap_or_else(|| "/".into());
    let page = page(Notes::sample(Duration::from_millis(300)));
    App::new(page, rdom_css::from_css(CSS))?
        .with_location(&start)?
        .run()?;
    Ok(())
}

// ── The screens ─────────────────────────────────────────────────────

#[derive(Clone)]
struct Screens {
    notes: Notes,
    main: NodeId,
}

impl Screens {
    /// Show the screen of the location. It ends when the screen is there;
    /// when the app leaves before, it is dropped at an `.await`.
    async fn show(&self, page: DomHandle) {
        let at = page.with(|ctx| {
            ctx.dom.set_attribute(self.main, "aria-busy", "").ok();
            mark_current(ctx.dom);
            ctx.dom.location()
        });
        let shown = match at.segments()[..] {
            [] => self.list(&page).await,
            ["notes", id] => self.note(&page, id).await,
            ["notes", id, "edit"] => self.edit(&page, id).await,
            ["settings"] => self.settings(&page),
            _ => Err(format!("There is nothing at {at}.")),
        };
        page.with(|ctx| {
            if let Err(why) = shown {
                self.fill(
                    ctx.dom,
                    "<p class=\"error\"></p> <a href=\"/\">All notes</a>",
                );
                write(ctx.dom, ".error", &why);
            }
            ctx.dom.remove_attribute(self.main, "aria-busy").ok();
        });
    }

    async fn list(&self, page: &DomHandle) -> Result<(), String> {
        let notes = self.notes.all().await?;
        page.with(|ctx| {
            self.fill(ctx.dom, "<h1>Notes</h1><ul></ul>");
            let list = find(ctx.dom, "main ul").expect("just made");
            for note in notes {
                let item = ctx.dom.create_element("li");
                let link = ctx.dom.create_element("a");
                let text = ctx.dom.create_text_node(&note.title);
                let href = format!("/notes/{}", note.id);
                ctx.dom.set_attribute(link, "href", &href).ok();
                ctx.dom.append_child(link, text).ok();
                ctx.dom.append_child(item, link).ok();
                ctx.dom.append_child(list, item).ok();
            }
        });
        Ok(())
    }

    async fn note(&self, page: &DomHandle, id: &str) -> Result<(), String> {
        let note = self.notes.get(id).await?;
        page.with(|ctx| {
            // Relative to `/notes/2`: `2/edit` beside it is `/notes/2/edit`.
            let html = format!("<h1></h1><p></p><a href=\"{}/edit\">Edit</a>", note.id);
            self.fill(ctx.dom, &html);
            write(ctx.dom, "main h1", &note.title);
            write(ctx.dom, "main p", &note.text);
        });
        Ok(())
    }

    async fn edit(&self, page: &DomHandle, id: &str) -> Result<(), String> {
        let note = self.notes.get(id).await?;
        let back = format!("/notes/{}", note.id);
        page.with(|ctx| {
            self.fill(
                ctx.dom,
                r#"<h1>Edit</h1>
                <form>
                  <label>Title <input name="title" required autofocus></label>
                  <label>Text <textarea name="text"></textarea></label>
                  <button>Save</button> <span class="error" role="alert"></span>
                </form>"#,
            );
            let form = find(ctx.dom, "form").expect("just made");
            let title = find(ctx.dom, "[name=title]").expect("just made");
            let text = find(ctx.dom, "[name=text]").expect("just made");
            let save = find(ctx.dom, "form button").expect("just made");
            ctx.dom.node_mut(title).set_value(&note.title).ok();
            ctx.dom.node_mut(text).set_value(&note.text).ok();

            listen(ctx.dom, form, "input", move |ctx| {
                ctx.dom.set_attribute(form, "data-unsaved", "").ok();
            });
            let notes = self.notes.clone();
            listen(ctx.dom, form, "submit", move |ctx| {
                ctx.event.prevent_default();
                let value = |n| ctx.dom.node(n).value().unwrap_or_default();
                let changed = Note {
                    id: note.id,
                    title: value(title),
                    text: value(text),
                };
                let (notes, back) = (notes.clone(), back.clone());
                // Sent once: a disabled button sends no form, nor does Enter.
                ctx.dom.node_mut(save).set_disabled(true).ok();
                // A save goes on when the person leaves, but leads nowhere.
                let left = ctx.dom.navigation().signal();
                ctx.spawn(async move |page| {
                    let saved = notes.save(changed).await;
                    if left.is_aborted() {
                        return;
                    }
                    page.with(|ctx| match saved {
                        Ok(()) => {
                            ctx.dom.remove_attribute(form, "data-unsaved").ok();
                            leave_form(ctx.dom, &back);
                        }
                        Err(why) => {
                            ctx.dom.node_mut(save).set_disabled(false).ok();
                            write(ctx.dom, "form .error", &why);
                        }
                    });
                });
            });
        });
        Ok(())
    }

    fn settings(&self, page: &DomHandle) -> Result<(), String> {
        page.with(|ctx| {
            self.fill(
                ctx.dom,
                r#"<h1>Settings</h1><label><input type="checkbox"> Newest first</label>"#,
            );
            let check = find(ctx.dom, "main input").expect("just made");
            let newest_first = self.notes.newest_first();
            ctx.dom.node_mut(check).set_checked(newest_first).ok();
            let notes = self.notes.clone();
            listen(ctx.dom, check, "change", move |ctx| {
                notes.set_newest_first(ctx.dom.node(check).checked());
            });
        });
        Ok(())
    }

    /// Put a screen in the place of the last one. `html` is the app's own
    /// markup; what a person wrote goes in with [`write`], as text.
    fn fill(&self, dom: &mut TuiDom, html: &str) {
        let filled = dom.node_mut(self.main).set_inner_html(html);
        filled.expect("the screen's markup parses");
    }
}

/// Back to where the form was opened. When the app started at the form there
/// is no way back: `to` takes its place.
fn leave_form(dom: &mut TuiDom, to: &str) {
    let mut navigation = dom.navigation();
    if navigation.can_go_back() {
        navigation.back().ok();
    } else {
        let options = NavigateOptions::new().replace(true);
        navigation.navigate_with(to, options).ok();
    }
}

/// Mark the link of the shell that leads to the current location.
fn mark_current(dom: &mut TuiDom) {
    let at = dom.location();
    let links = dom.query_selector_all("nav a");
    let links: Vec<NodeId> = links.iter().map(|link| link.id()).collect();
    for link in links {
        if dom.node(link).get_attribute("href") == Some(at.pathname()) {
            dom.set_attribute(link, "aria-current", "page").ok();
        } else {
            dom.remove_attribute(link, "aria-current").ok();
        }
    }
}

// ── Unsaved changes ─────────────────────────────────────────────────

/// Whether the form has unsaved changes: then the navigation is canceled and
/// the person asked, and it goes on when they say so.
fn holds_unsaved(ctx: &mut TuiEventCtx<'_>) -> bool {
    let Some(form) = find(ctx.dom, "form[data-unsaved]") else {
        return false;
    };
    let to = ctx.event.detail.as_navigate().expect("a `navigate` event");
    let (href, key) = (to.destination.href(), to.key);
    let replaces = to.navigation_type == NavigationType::Replace;
    ctx.event.prevent_default();

    ask_to_leave(ctx.dom, move |ctx| {
        ctx.dom.remove_attribute(form, "data-unsaved").ok();
        let mut navigation = ctx.dom.navigation();
        // An entry of the history again, or a new one.
        match key {
            Some(key) => navigation.traverse_to(key),
            None => {
                let options = NavigateOptions::new().replace(replaces);
                navigation.navigate_with(&href, options)
            }
        }
        .ok();
    });
    true
}

/// The same for Ctrl+C. A second one, with the question open, quits.
fn holds_unsaved_at_quit(ctx: &mut TuiEventCtx<'_>) {
    let asked = find(ctx.dom, "#unsaved[open]").is_some();
    if !asked && find(ctx.dom, "form[data-unsaved]").is_some() {
        ctx.event.prevent_default();
        ask_to_leave(ctx.dom, |ctx| ctx.app_handle().quit());
    }
}

/// Ask whether to leave without saving, and `go` when they say so.
fn ask_to_leave(dom: &mut TuiDom, go: impl Fn(&mut TuiEventCtx<'_>) + 'static) {
    let ask = find(dom, "#unsaved").expect("in the shell");
    let leave = find(dom, "#leave").expect("in the shell");
    // Once, and no more when the dialog closes.
    let closed = AbortController::new();
    let options = ListenerOptions::default().with_signal(closed.signal());
    let on_leave = dom.add_event_listener(leave, "click", options, move |ctx| {
        close_unsaved(ctx.dom);
        go(ctx);
    });
    on_leave.expect("in the document");
    let options = ListenerOptions::once();
    let on_close = dom.add_event_listener(ask, "close", options, move |_| closed.abort());
    on_close.expect("in the document");
    dialog::show_modal(dom, ask).ok();
}

fn close_unsaved(dom: &mut TuiDom) {
    if let Some(ask) = find(dom, "#unsaved") {
        dialog::close(dom, ask, "");
    }
}

// ── The service: a server or a database in a real app ───────────────

#[derive(Clone, Debug)]
struct Note {
    id: usize,
    title: String,
    text: String,
}

/// Knows nothing of the page, so it is tested without one.
#[derive(Clone)]
struct Notes {
    all: Rc<RefCell<Vec<Note>>>,
    newest_first: Rc<RefCell<bool>>,
    takes: Duration,
}

impl Notes {
    fn sample(takes: Duration) -> Self {
        let note = |id: usize| Note {
            id,
            title: format!("Note {id}"),
            text: format!("What note {id} says."),
        };
        Self {
            all: Rc::new(RefCell::new((1..=40).map(note).collect())),
            newest_first: Rc::default(),
            takes,
        }
    }

    async fn all(&self) -> Result<Vec<Note>, String> {
        tokio::time::sleep(self.takes).await;
        let mut all = self.all.borrow().clone();
        if self.newest_first() {
            all.reverse();
        }
        Ok(all)
    }

    async fn get(&self, id: &str) -> Result<Note, String> {
        tokio::time::sleep(self.takes).await;
        let all = self.all.borrow();
        let found = all.iter().find(|n| n.id.to_string() == id);
        found
            .cloned()
            .ok_or_else(|| format!("There is no note {id}."))
    }

    async fn save(&self, note: Note) -> Result<(), String> {
        tokio::time::sleep(self.takes).await;
        let mut all = self.all.borrow_mut();
        let old = all.iter_mut().find(|n| n.id == note.id);
        *old.ok_or("The note is gone.")? = note;
        Ok(())
    }

    fn newest_first(&self) -> bool {
        *self.newest_first.borrow()
    }

    fn set_newest_first(&self, on: bool) {
        *self.newest_first.borrow_mut() = on;
    }
}

// ── Small helpers ───────────────────────────────────────────────────

fn find(dom: &TuiDom, selector: &str) -> Option<NodeId> {
    dom.query_selector(selector).map(|node| node.id())
}

fn write(dom: &mut TuiDom, selector: &str, text: &str) {
    if let Some(node) = find(dom, selector) {
        dom.set_text_content(node, text).ok();
    }
}

fn listen(
    dom: &mut TuiDom,
    node: NodeId,
    event: &str,
    listener: impl FnMut(&mut TuiEventCtx<'_>) + 'static,
) {
    dom.add_event_listener(node, event, ListenerOptions::default(), listener)
        .expect("the element is there");
}

// ── Tests: act as a person does, look at the page ───────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use rdom_tui::TestBackend;
    use rdom_tui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    /// The app at `href`, headless, and a runtime for its service.
    struct Person {
        app: App<TestBackend>,
        _runtime: tokio::runtime::Runtime,
    }

    impl Person {
        fn at(href: &str) -> Self {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            let terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
            let page = page(Notes::sample(Duration::from_millis(5)));
            let app = App::with_backend(page, rdom_css::from_css(CSS), terminal)
                .unwrap()
                .with_location(href)
                .unwrap();
            let mut person = Self {
                app,
                _runtime: runtime,
            };
            person.waits();
            person
        }

        /// Until nothing loads: no sleep, no guess.
        fn waits(&mut self) {
            let _in = self._runtime.enter();
            let limit = Duration::from_secs(10);
            let done = self.app.wait_until(limit, |app| app.pending_tasks() == 0);
            assert!(done.unwrap(), "still loading");
        }

        fn presses(&mut self, code: KeyCode, modifiers: KeyModifiers) {
            let _in = self._runtime.enter();
            let key = KeyEvent::new(code, modifiers);
            self.app.handle_event(Event::Key(key));
        }

        fn types(&mut self, text: &str) {
            for c in text.chars() {
                self.presses(KeyCode::Char(c), KeyModifiers::NONE);
            }
        }

        /// Tab to the element, then Enter.
        fn opens(&mut self, selector: &str) {
            let node = find(self.app.dom(), selector).expect(selector);
            for _ in 0..100 {
                if self.app.dom().focused() == Some(node) {
                    return self.presses(KeyCode::Enter, KeyModifiers::NONE);
                }
                self.presses(KeyCode::Tab, KeyModifiers::NONE);
            }
            panic!("Tab does not reach {selector}");
        }

        fn sees(&self, selector: &str) -> String {
            let node = find(self.app.dom(), selector).expect(selector);
            self.app.dom().node(node).text_content()
        }

        fn is_at(&self) -> String {
            self.app.dom().location().href()
        }
    }

    #[test]
    fn it_starts_at_any_screen() {
        assert_eq!(Person::at("/").sees("main h1"), "Notes");
        assert_eq!(Person::at("/notes/7").sees("main h1"), "Note 7");
        assert_eq!(Person::at("/settings").sees("main h1"), "Settings");
        let lost = Person::at("/nowhere");
        assert_eq!(lost.sees(".error"), "There is nothing at /nowhere.");
        assert_eq!(
            Person::at("/notes/99").sees(".error"),
            "There is no note 99."
        );
    }

    #[test]
    fn a_link_opens_a_note_and_back_returns_to_its_place() {
        let mut person = Person::at("/");
        person.opens("[href='/notes/30']");
        person.waits();
        assert_eq!(person.sees("main p"), "What note 30 says.");
        person.presses(KeyCode::Left, KeyModifiers::ALT);
        person.waits();
        assert_eq!(person.sees("main h1"), "Notes");
        let link = find(person.app.dom(), "[href='/notes/30']");
        assert_eq!(person.app.dom().focused(), link);
        let main = find(person.app.dom(), "main").unwrap();
        assert!(
            person.app.dom().node(main).scroll_top() > Some(0),
            "scrolled to it"
        );
    }

    #[test]
    fn a_note_left_while_it_loads_never_shows() {
        let mut person = Person::at("/");
        person.opens("[href='/notes/3']");
        assert_eq!(person.is_at(), "/notes/3");
        person.opens("[href='/settings']");
        person.waits();
        assert_eq!(person.sees("main h1"), "Settings");
    }

    #[test]
    fn a_saved_form_leads_back_to_the_note() {
        let mut person = Person::at("/");
        person.opens("[href='/notes/2']");
        person.waits();
        person.opens("main a");
        person.waits();
        assert_eq!(person.is_at(), "/notes/2/edit");
        person.types("!");
        person.opens("form button");
        person.waits();
        assert_eq!(person.is_at(), "/notes/2");
        assert!(person.sees("main h1").contains('!'));
        person.presses(KeyCode::Esc, KeyModifiers::NONE);
        person.waits();
        assert_eq!(person.is_at(), "/", "one Back, to the list");
    }

    #[test]
    fn a_form_the_app_started_at_leads_to_the_note() {
        let mut person = Person::at("/notes/2/edit");
        person.opens("form button");
        person.waits();
        assert_eq!(person.is_at(), "/notes/2");
        assert!(!person.app.dom_mut().navigation().can_go_back());
    }

    #[test]
    fn a_save_does_not_call_back_a_person_who_left() {
        let mut person = Person::at("/notes/2/edit");
        person.types("!");
        person.opens("form button");
        person.opens("[href='/settings']");
        person.opens("#leave");
        person.waits();
        assert_eq!(person.is_at(), "/settings");
        assert_eq!(person.sees("main h1"), "Settings");
    }

    #[test]
    fn a_form_is_sent_once() {
        let mut person = Person::at("/notes/2/edit");
        person.presses(KeyCode::Enter, KeyModifiers::NONE);
        person.presses(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(person.app.pending_tasks(), 1);
        person.waits();
        assert_eq!(person.is_at(), "/notes/2");
    }

    #[test]
    fn unsaved_changes_hold_the_person() {
        let mut person = Person::at("/notes/2");
        person.opens("main a");
        person.waits();
        person.types("draft ");
        person.presses(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(person.is_at(), "/notes/2/edit");
        assert!(find(person.app.dom(), "dialog[open]").is_some());
        // `Stay` has the focus.
        person.presses(KeyCode::Enter, KeyModifiers::NONE);
        assert!(find(person.app.dom(), "dialog[open]").is_none());
        assert!(find(person.app.dom(), "form[data-unsaved]").is_some());

        person.presses(KeyCode::Esc, KeyModifiers::NONE);
        person.opens("#leave");
        person.waits();
        assert_eq!(person.is_at(), "/notes/2");
        assert_eq!(person.sees("main h1"), "Note 2");
        // Back took it there, so the form is ahead.
        assert!(person.app.dom_mut().navigation().can_go_forward());
    }

    #[test]
    fn unsaved_changes_hold_the_person_who_quits() {
        let ctrl_c = |person: &mut Person| {
            person.presses(KeyCode::Char('c'), KeyModifiers::CONTROL);
            person.app.advance(0).unwrap();
        };
        let mut person = Person::at("/notes/2/edit");
        person.types("draft ");
        ctrl_c(&mut person);
        assert!(!person.app.quit_requested());
        // `Stay` has the focus.
        person.presses(KeyCode::Enter, KeyModifiers::NONE);
        assert!(find(person.app.dom(), "dialog[open]").is_none());
        assert!(find(person.app.dom(), "form[data-unsaved]").is_some());

        ctrl_c(&mut person);
        person.opens("#leave");
        person.app.advance(0).unwrap();
        assert!(person.app.quit_requested());

        let mut person = Person::at("/notes/2/edit");
        person.types("draft ");
        ctrl_c(&mut person);
        ctrl_c(&mut person);
        assert!(person.app.quit_requested(), "twice is meant");

        let mut person = Person::at("/notes/2/edit");
        ctrl_c(&mut person);
        assert!(person.app.quit_requested(), "nothing to lose");
    }

    /// What was held goes on as it was: a reload, a `replace`.
    #[test]
    fn leaving_repeats_what_was_held() {
        let mut person = Person::at("/notes/2/edit");
        person.types("draft ");
        assert!(person.app.dom_mut().navigation().reload().is_err());
        person.opens("#leave");
        person.waits();
        assert!(find(person.app.dom(), "form[data-unsaved]").is_none());
        let title = find(person.app.dom(), "[name=title]").unwrap();
        let title = person.app.dom().node(title).value();
        assert_eq!(title.as_deref(), Some("Note 2"));

        person.types("draft ");
        let options = NavigateOptions::new().replace(true);
        let mut navigation = person.app.dom_mut().navigation();
        assert!(navigation.navigate_with("/settings", options).is_err());
        person.opens("#leave");
        person.waits();
        assert_eq!(person.is_at(), "/settings");
        assert!(!person.app.dom_mut().navigation().can_go_back());
    }

    #[test]
    fn a_setting_changes_the_list() {
        let mut person = Person::at("/settings");
        let check = find(person.app.dom(), "main input").unwrap();
        while person.app.dom().focused() != Some(check) {
            person.presses(KeyCode::Tab, KeyModifiers::NONE);
        }
        person.presses(KeyCode::Char(' '), KeyModifiers::NONE);
        person.opens("nav a");
        person.waits();
        assert_eq!(person.sees("main li"), "Note 40");
    }
}
