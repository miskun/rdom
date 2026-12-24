//! An app at its locations (`specs/NAVIGATION.md`): a session starts at one,
//! goes to others, forks and varies from there, and every capture says where
//! it was taken.

use std::cell::RefCell;
use std::error::Error;
use std::io::Write;
use std::rc::Rc;
use std::time::Duration;

use rdom_capture::protocol::{code, serve_io};
use rdom_capture::variants::whatif::Candidate;
use rdom_capture::{
    CaptureApp, CaptureRequest, Environment, Layer, Raster, Session, SessionError, Step,
};
use rdom_tui::prelude::*;
use rdom_tui::render::{Terminal, TestBackend};
use rdom_tui::runtime::record::Recorder;
use serde_json::{Value, json};

/// Shows each location's path; `/slow/…` once a thread answered. `/private`
/// leads to `/login`. `/locked` is refused, which a second line counts.
///
/// Fixtures: "own-app" does not build with `Environment::app`; "drawn" draws
/// while it is built; "records" records itself into `log`.
#[derive(Default)]
struct Notes {
    log: Shared,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Shared {
    fn text(&self) -> String {
        String::from_utf8(self.0.borrow().clone()).unwrap()
    }
}

impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl CaptureApp for Notes {
    fn build(
        &self,
        env: &Environment,
        fixture: Option<&str>,
    ) -> Result<App<TestBackend>, Box<dyn Error>> {
        let mut dom = TuiDom::new();
        let root = dom.root();
        let main = dom.create_element("main");
        let status = dom.create_element("p");
        dom.append_child(root, main)?;
        dom.append_child(root, status)?;
        let (mut shown, mut refused) = (0, 0);
        dom.add_event_listener(root, "navigate", ListenerOptions::default(), move |ctx| {
            let to = ctx.event.detail.as_navigate().unwrap().destination.clone();
            match to.segments()[..] {
                ["private"] => {
                    ctx.dom.navigation().navigate("/login").ok();
                }
                ["locked"] => {
                    refused += 1;
                    let said = format!("save first {refused}");
                    ctx.dom.set_text_content(status, &said).ok();
                    ctx.event.prevent_default();
                }
                _ => {
                    shown += 1;
                    ctx.intercept(async move |page| show(page, main, shown).await);
                }
            }
        })?;
        if fixture == Some("own-app") {
            let backend = TestBackend::new(env.viewport.width, env.viewport.height);
            return Ok(App::with_backend(
                dom,
                Stylesheet::new(),
                Terminal::new(backend)?,
            )?);
        }
        let mut app = env.app(dom, Stylesheet::new())?;
        if fixture == Some("drawn") {
            app.draw_if_dirty()?;
        }
        if fixture == Some("records") {
            app = app.with_recorder(Recorder::new(self.log.clone()));
        }
        Ok(app)
    }
}

/// Shows the location and which screen of the run it is.
async fn show(page: DomHandle, main: NodeId, shown: u32) {
    let at = page.with(|ctx| ctx.dom.location());
    if at.segments().first() == Some(&"slow") {
        let (send, answer) = tokio::sync::oneshot::channel();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            let _ = send.send(());
        });
        let _ = answer.await;
    }
    let text = format!("{shown} {}", at.href());
    page.with(|ctx| ctx.dom.set_text_content(main, &text).ok());
}

fn env() -> Environment {
    Environment::default().with_viewport(24, 3)
}

fn open(env: Environment, fixture: Option<&str>) -> Session<Notes> {
    let mut s = Session::new(Notes::default());
    s.open(env, fixture).unwrap();
    s
}

/// The location a capture says, and the row the screen is in.
fn at(s: &Session<Notes>) -> (String, String) {
    let c = s
        .capture(&CaptureRequest::with_layers([Layer::Grid]))
        .unwrap();
    let row = c.grid.unwrap().row_text(0).trim_end().to_string();
    (c.meta.location, row)
}

fn is_at(s: &Session<Notes>, location: &str, row: &str) {
    assert_eq!(at(s), (location.to_string(), row.to_string()));
}

/// What the app said when it refused `/locked`.
fn status(s: &Session<Notes>) -> String {
    let c = s
        .capture(&CaptureRequest::with_layers([Layer::Grid]))
        .unwrap();
    c.grid.unwrap().row_text(1).trim_end().to_string()
}

// ── the start ──

#[test]
fn an_app_opens_at_the_environments_location() {
    is_at(&open(env(), None), "/", "1 /");
    let there = env().with_location("/notes/2/edit?q=a");
    for fixture in [None, Some("own-app"), Some("drawn")] {
        let s = open(there.clone(), fixture);
        // An app that builds its own App and has not drawn, too; one that
        // drew is there already, and shows it once.
        is_at(&s, "/notes/2/edit?q=a", "1 /notes/2/edit?q=a");
    }
    // A redirect at the start is the app's to make.
    let s = open(env().with_location("/private"), None);
    is_at(&s, "/login", "1 /login");
}

#[test]
fn a_start_that_is_no_location_is_refused_by_name() {
    let mut s = open(env(), None);
    for bad in ["https://example.org/a", "//host/a", "app:notes"] {
        let there = env().with_location(bad);
        let err = s.open(there.clone(), None).unwrap_err();
        assert!(matches!(err, SessionError::InvalidEnvironment(_)), "{err}");
        assert!(err.to_string().contains(bad), "{err}");
        // Built without a session: an error too, not a panic.
        let err = Notes::default().build(&there, None).err().unwrap();
        assert!(err.to_string().contains(bad), "{err}");
    }
    is_at(&s, "/", "1 /");
}

#[test]
fn an_environment_with_a_location_reads_back() {
    let there = env().with_location("/notes/2");
    let text = serde_json::to_string(&there).unwrap();
    assert!(text.contains(r#""location":"/notes/2""#), "{text}");
    assert_eq!(serde_json::from_str::<Environment>(&text).unwrap(), there);
    assert_ne!(there, env());
    let without: Environment = serde_json::from_str("{}").unwrap();
    assert_eq!(without.location, None);
}

// ── going elsewhere ──

#[test]
fn a_capture_after_navigate_shows_the_screen_and_says_where() {
    let mut s = open(env(), None);
    let change = s.navigate("/notes/2").unwrap();
    assert!(change.cells_changed > 0);
    assert_eq!(change.pending_tasks, 0);
    is_at(&s, "/notes/2", "2 /notes/2");
    // Relative, as a link on that screen.
    s.navigate("3#end").unwrap();
    is_at(&s, "/notes/3#end", "3 /notes/3#end");
    let hrefs = ["/notes/2", "3#end"].map(|h| Step::Navigate { href: h.into() });
    assert_eq!(s.log(), hrefs);
    // The environment holds where it started.
    assert_eq!(s.environment().unwrap().location, None);
}

#[test]
fn a_screen_that_loads_is_there_once_settled() {
    let mut s = open(env(), None);
    assert_eq!(s.navigate("/slow/1").unwrap().pending_tasks, 1);
    is_at(&s, "/slow/1", "1 /");
    // Left while it loads: only the last screen comes.
    s.navigate("/slow/2").unwrap();
    assert_eq!(s.settle(20_000).unwrap().pending_tasks, 0);
    is_at(&s, "/slow/2", "3 /slow/2");
    is_at(&s.fork().unwrap(), "/slow/2", "3 /slow/2");
}

#[test]
fn a_canceled_navigation_is_an_error_and_the_session_goes_on() {
    let mut s = open(env().with_location("/notes/1"), None);
    let err = s.navigate("/locked").unwrap_err();
    assert_eq!(
        err.to_string(),
        r#"navigate to "/locked": a navigate listener canceled it; the app is at /notes/1"#
    );
    is_at(&s, "/notes/1", "1 /notes/1");
    // What the listener did is on the frame, and in the log: a fork does it.
    assert_eq!(status(&s), "save first 1");
    let f = s.fork().unwrap();
    assert_eq!((status(&f), f.log()), (status(&s), s.log()));
    // A fork of the fork, and both go on.
    let mut f = f.fork().unwrap();
    f.navigate("/notes/2").unwrap();
    is_at(&f, "/notes/2", "2 /notes/2");
    is_at(&s, "/notes/1", "1 /notes/1");
    s.navigate("/locked").unwrap_err();
    assert_eq!(status(&s.fork().unwrap()), "save first 2");
}

#[test]
fn a_redirect_is_an_error_that_says_where_the_app_is() {
    let mut s = open(env(), None);
    let err = s.navigate("/private").unwrap_err();
    assert!(
        matches!(&err, SessionError::NotNavigated { location, .. } if location == "/login"),
        "{err}"
    );
    is_at(&s, "/login", "2 /login");
    is_at(&s.fork().unwrap(), "/login", "2 /login");
}

#[test]
fn an_href_outside_the_app_runs_nothing() {
    let mut s = open(env(), None);
    for bad in ["https://example.org", "mailto:a@example.org", "//host"] {
        let err = s.navigate(bad).unwrap_err();
        assert!(matches!(err, SessionError::InvalidInput(_)), "{err}");
        assert!(err.to_string().contains(bad), "{err}");
    }
    assert_eq!(s.log(), []);
    s.close();
    assert!(matches!(s.navigate("/a"), Err(SessionError::NotOpen)));
}

// ── forks and variants ──

#[test]
fn a_fork_navigates_alone() {
    let mut s = open(env().with_location("/notes/1"), None);
    s.navigate("/notes/2").unwrap();
    let mut f = s.fork().unwrap();
    f.navigate("/notes/3").unwrap();
    is_at(&f, "/notes/3", "3 /notes/3");
    is_at(&s, "/notes/2", "2 /notes/2");
    assert_eq!(s.log().len(), 1);
}

#[test]
fn a_candidate_navigates_alone() {
    let s = open(env(), None);
    let to =
        |name: &str, href: &str| Candidate::new(name, vec![Step::Navigate { href: href.into() }]);
    let tried = [to("other", "/notes/2"), to("refused", "/locked")];
    let outcomes = s.whatif(&tried, 0, None).unwrap();
    let grid = outcomes[0].grid.as_ref().unwrap();
    assert_eq!(grid.row_text(0).trim_end(), "2 /notes/2");
    assert!(outcomes[0].diff.as_ref().unwrap().cells_changed > 0);
    let why = outcomes[1].error.as_deref().unwrap();
    assert!(why.contains("canceled it"), "{why}");
    is_at(&s, "/", "1 /");
}

#[test]
fn locations_are_an_axis_of_a_matrix() {
    let mut s = open(env(), None);
    let axis = vec![vec![
        json!({"location": "/notes/1"}),
        json!({"location": "/slow"}),
        json!({"location": "https://example.org"}),
        json!({"location": null}),
    ]];
    let made = s.matrix(&axis, 0).unwrap();
    assert_eq!(made[0].label, "location=/notes/1");
    let row = |i: usize| {
        let grid = made[i].grid.as_ref().unwrap();
        grid.row_text(0).trim_end().to_string()
    };
    assert_eq!((row(0), row(3)), ("1 /notes/1".into(), "1 /".into()));
    let why = made[2].error.as_deref().unwrap();
    assert!(why.contains("https://example.org"), "{why}");
    assert!(made.iter().all(|v| v.notes.is_empty()));
    is_at(&s, "/", "1 /");
    // The session's own navigation leaves a variant's location: said.
    s.navigate("/notes/9").unwrap();
    let made = s.matrix(&axis[..], 0).unwrap();
    assert!(made[0].notes[0].contains("/notes/9"), "{:?}", made[0].notes);
    assert!(made[3].notes.is_empty(), "{:?}", made[3].notes);
}

// ── the views and the protocol ──

#[test]
fn the_report_says_where_the_frame_was_taken() {
    let s = open(env().with_location("/notes/2"), None);
    let profile = rdom_capture::Profile::default_profile();
    let page = s.report(Raster::new(&profile, 1).unwrap()).unwrap();
    // The page's script reads it from the data.
    assert!(page.contains("${m.location}"));
    assert!(page.contains(r#""location":"/notes/2""#));
}

#[test]
fn a_capture_from_before_locations_still_reads() {
    let s = open(env(), None);
    let c = s.capture(&CaptureRequest::default()).unwrap();
    let mut old: Value = serde_json::from_str(&c.to_json()).unwrap();
    old["meta"].as_object_mut().unwrap().remove("location");
    old["meta"]["env"]
        .as_object_mut()
        .unwrap()
        .remove("location");
    let read: rdom_capture::Capture = serde_json::from_value(old).unwrap();
    assert_eq!(read, c);
}

#[test]
fn navigate_over_the_protocol() {
    let requests = [
        ("navigate", json!({"href": "/a"})),
        ("open", json!({"env": {"location": "/notes/1"}})),
        ("capture", json!({})),
        ("navigate", json!({"href": "/notes/2"})),
        ("capture", json!({})),
        ("navigate", json!({"href": "/private"})),
        ("navigate", json!({"href": "https://example.org"})),
        ("navigate", json!({"href": "/a", "replace": true})),
        ("open", json!({"env": {"location": "//host"}})),
    ];
    let script: String = requests
        .iter()
        .map(|(method, params)| {
            json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string()
                + "\n"
        })
        .collect();
    let mut out = Vec::new();
    serve_io(Notes::default(), script.as_bytes(), &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let answers: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let error = |i: usize| answers[i]["error"]["code"].as_i64();
    assert_eq!(error(0), Some(code::NOT_OPEN));
    assert_eq!(answers[2]["result"]["meta"]["location"], "/notes/1");
    assert_eq!(answers[2]["result"]["meta"]["env"]["location"], "/notes/1");
    assert!(answers[3]["result"]["cells_changed"].as_u64() > Some(0));
    assert_eq!(answers[4]["result"]["meta"]["location"], "/notes/2");
    assert_eq!(error(5), Some(code::NOT_NAVIGATED));
    assert_eq!(answers[5]["error"]["data"], json!({"location": "/login"}));
    assert_eq!(error(6), Some(code::INVALID_INPUT));
    assert_eq!(error(7), Some(code::INVALID_PARAMS));
    assert_eq!(error(8), Some(code::INVALID_ENVIRONMENT));
}

// ── recordings ──

/// A recording of an app that started at `/notes/2`: its header with the
/// location, and without, as before there were any.
fn recordings() -> (String, String) {
    let there = env().with_location("/notes/2");
    let notes = Notes::default();
    let mut app = there.enforce(notes.build(&there, Some("records")).unwrap());
    app.advance(0).unwrap();
    app.advance(40).unwrap();
    let log = notes.log.text();
    let (header, body) = log.split_once('\n').unwrap();
    let old: Vec<&str> = header
        .split(' ')
        .filter(|field| !field.starts_with("location="))
        .collect();
    let old = old.join(" ");
    (
        format!("{old} location=/notes/2\n{body}"),
        format!("{old}\n{body}"),
    )
}

#[test]
fn a_recording_replays_from_where_it_started() {
    let (new, old) = recordings();
    let there = env().with_location("/notes/2");
    for log in [&new, &old] {
        let r = open(there.clone(), None).replay(log, None).unwrap();
        assert_eq!(r.divergence, None, "{log}");
        assert!(r.frames_checked > 0, "{r:?}");
    }
    let err = open(env(), None).replay(&new, None).unwrap_err();
    let err = err.to_string();
    assert!(
        err.contains("starts at /notes/2 and the session at /:"),
        "{err}"
    );
    // One without a location is not checked for it: its frames are.
    let r = open(env(), None).replay(&old, None).unwrap();
    assert!(r.divergence.is_some(), "{r:?}");
}

#[test]
fn a_recordings_start_is_where_it_was_asked_to_start() {
    // The app went on to `/login` at once, there and here.
    let (new, _) = recordings();
    let (header, _) = new.split_once('\n').unwrap();
    let log = header.replace("/notes/2", "/private");
    let mut s = open(env().with_location("/private"), None);
    is_at(&s, "/login", "1 /login");
    s.replay(&log, None).unwrap();
}

#[test]
fn a_navigation_ends_what_an_apps_own_recording_can_replay() {
    let notes = Notes::default();
    let log = notes.log.clone();
    let mut s = Session::new(notes);
    s.open(env(), Some("records")).unwrap();
    s.navigate("/notes/2").unwrap();
    // The session has the step, so it still forks; the recording has not.
    assert_eq!(s.log().len(), 1);
    let recorded = log.text();
    let r = open(env(), None).replay(&recorded, None).unwrap();
    let why = r.unreplayable.unwrap();
    assert!(why.contains("navigated"), "{why}\n{recorded}");
    is_at(&s.fork().unwrap(), "/notes/2", "2 /notes/2");
}
