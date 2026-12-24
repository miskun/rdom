//! ASYNC phase 4 (`specs/ASYNC.md`): `settle` waits for the app's tasks and
//! says how many are left; a fork waits for them again.

use std::error::Error;
use std::time::Duration;

use rdom_capture::protocol::serve_io;
use rdom_capture::{CaptureApp, Environment, Input, MAX_SETTLE_MS, Session, SessionError};
use rdom_tui::prelude::*;

/// A button whose click asks a thread for the word `loaded`; in the fixture
/// `endless` it never comes.
struct Loads;

impl CaptureApp for Loads {
    fn build(
        &self,
        env: &Environment,
        fixture: Option<&str>,
    ) -> Result<App<TestBackend>, Box<dyn Error>> {
        let endless = fixture == Some("endless");
        let mut dom = TuiDom::new();
        let root = dom.root();
        let button = dom.create_element("button");
        let status = dom.create_element("p");
        dom.append_child(root, button)?;
        dom.append_child(root, status)?;
        dom.add_event_listener(button, "click", ListenerOptions::default(), move |ctx| {
            ctx.dom.set_text_content(status, "loading").ok();
            let (send, answer) = tokio::sync::oneshot::channel();
            ctx.spawn(async move |page| {
                let word = answer.await.unwrap_or("nothing");
                page.with(|ctx| ctx.dom.set_text_content(status, word).ok());
            });
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                if endless {
                    std::mem::forget(send);
                } else {
                    let _ = send.send("loaded");
                }
            });
        })?;
        dom.node_mut(button).focus();
        Ok(env.app(dom, Stylesheet::new())?)
    }
}

fn pressed(fixture: Option<&str>) -> Session<Loads> {
    let mut s = Session::new(Loads);
    let env = Environment::default().with_viewport(12, 3);
    s.open(env, fixture).unwrap();
    let change = s
        .input(&[Input::Key {
            key: "enter".into(),
        }])
        .unwrap();
    assert_eq!(change.pending_tasks, 1);
    s
}

#[test]
fn settle_waits_for_the_tasks_and_draws_what_they_changed() {
    let mut s = pressed(None);
    let change = s.settle(20_000).unwrap();
    assert_eq!(change.pending_tasks, 0);
    assert!(change.cells_changed > 0);
    assert_eq!(change.time_ms, 0, "the virtual clock stands still");
    assert!(
        s.app()
            .unwrap()
            .dom()
            .outer_markup(s.app().unwrap().dom().root())
            .contains("loaded")
    );
    // The fork's own thread is waited for in the same place.
    assert_eq!(s.fork().unwrap().log(), s.log());
}

#[test]
fn settle_says_what_is_left_at_its_limit() {
    let mut s = pressed(Some("endless"));
    assert_eq!(s.settle(60).unwrap().pending_tasks, 1);
    let too_long = s.settle(MAX_SETTLE_MS + 1);
    assert!(matches!(too_long, Err(SessionError::InvalidInput(_))));
}

#[test]
fn settle_over_the_protocol() {
    let script = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"open"}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"input","params":{"inputs":[{"type":"key","key":"enter"}]}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","id":3,"method":"settle","params":{"limit_ms":20000}}"#,
        "\n",
    );
    let mut out = Vec::new();
    serve_io(Loads, script.as_bytes(), &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let answers: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(answers[1]["result"]["pending_tasks"], 1, "{out}");
    assert!(
        answers[2]["result"]["cells_changed"].as_u64() > Some(0),
        "{out}"
    );
    assert_eq!(answers[2]["result"].get("pending_tasks"), None);
}
