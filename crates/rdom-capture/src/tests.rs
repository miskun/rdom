//! Unit tests for the session, the grid, the views and the protocol, one
//! section per behavior.

use std::error::Error;

use crossterm::event::{Event, KeyCode, KeyModifiers};
use rdom_tui::render::TestBackend;
use rdom_tui::{App, Color, ColorDepth, ListenerOptions, TuiDom};

use crate::capture::{Attr, ColorValue, Grid, Layer};
use crate::env::{Depth, Environment, Viewport};
use crate::input::{Input, MouseAction, parse_key};
use crate::protocol::{METHODS, code, handle_line};
use crate::session::{CaptureRequest, Session, SessionError};
use crate::views::text::{TextOptions, text};
use crate::{CaptureApp, FixtureInfo};

// ── fixtures ──

/// A page with a line of text and a button; clicking the button (or
/// pressing Enter on it) appends "!" to the text. Fixture "panic-build"
/// panics while building; "panic-click" panics in the click listener;
/// "wrong-size" builds a 10×5 terminal whatever the environment says.
struct Page;

const CSS: &str = "p { color: #c0c0c0; } button { background: #224466; }";

impl CaptureApp for Page {
    fn build(
        &self,
        env: &Environment,
        fixture: Option<&str>,
    ) -> Result<App<TestBackend>, Box<dyn Error>> {
        if fixture == Some("panic-build") {
            panic!("boom while building");
        }
        let mut dom = TuiDom::new();
        let root = dom.root();
        let p = dom.create_element("p");
        let t = dom.create_text_node("hello");
        dom.append_child(p, t)?;
        dom.append_child(root, p)?;
        let b = dom.create_element("button");
        let label = dom.create_text_node("go");
        dom.append_child(b, label)?;
        dom.append_child(root, b)?;
        let panics = fixture == Some("panic-click");
        let _listener =
            dom.add_event_listener(b, "click", ListenerOptions::default(), move |ctx| {
                if panics {
                    panic!("boom in a listener");
                }
                let text = ctx.dom.text_content(t);
                ctx.dom
                    .node_mut(t)
                    .set_node_value(&format!("{text}!"))
                    .unwrap();
            });
        let sheet = rdom_css::from_css(CSS);
        if fixture == Some("wrong-size") {
            let terminal = rdom_tui::render::Terminal::new(TestBackend::new(10, 5))?;
            return Ok(App::with_backend(dom, sheet, terminal)?);
        }
        Ok(env.app(dom, sheet)?)
    }

    fn fixtures(&self) -> Vec<FixtureInfo> {
        ["plain", "panic-build", "panic-click", "wrong-size"]
            .into_iter()
            .map(|n| FixtureInfo::new(n, n))
            .collect()
    }
}

fn small() -> Environment {
    Environment {
        viewport: Viewport {
            width: 20,
            height: 4,
        },
        ..Environment::default()
    }
}

fn open(fixture: &str) -> Session<Page> {
    let mut s = Session::new(Page);
    s.open(small(), Some(fixture)).unwrap();
    s
}

fn grid(s: &Session<Page>) -> Grid {
    s.capture(&CaptureRequest::with_layers([Layer::Grid]))
        .unwrap()
        .grid
        .unwrap()
}

// ── colors ──

#[test]
fn color_values_round_trip_through_their_string_form() {
    for (c, s) in [
        (ColorValue::Default, "default"),
        (ColorValue::Rgb(0x1e, 0x1e, 0x1e), "#1e1e1e"),
        (ColorValue::Rgba(1, 2, 3, 4), "#01020304"),
        (ColorValue::Ansi(208), "ansi:208"),
    ] {
        assert_eq!(c.to_string(), s);
        assert_eq!(s.parse::<ColorValue>().unwrap(), c);
    }
    for bad in ["", "#12345", "#gggggg", "ansi:256", "red"] {
        assert!(bad.parse::<ColorValue>().is_err(), "{bad:?} parsed");
    }
    assert_eq!(ColorValue::from(Color::Indexed(3)), ColorValue::Ansi(3));
}

// ── keys ──

#[test]
fn keys_parse_modifiers_names_and_single_characters() {
    let k = parse_key("ctrl+s").unwrap();
    assert_eq!(
        (k.code, k.modifiers),
        (KeyCode::Char('s'), KeyModifiers::CONTROL)
    );
    let k = parse_key("shift+tab").unwrap();
    assert_eq!(k.code, KeyCode::BackTab);
    let k = parse_key("Ctrl+Alt+PageDown").unwrap();
    assert_eq!(
        (k.code, k.modifiers),
        (KeyCode::PageDown, KeyModifiers::CONTROL | KeyModifiers::ALT)
    );
    assert_eq!(parse_key("+").unwrap().code, KeyCode::Char('+'));
    let k = parse_key("ctrl++").unwrap();
    assert_eq!(
        (k.code, k.modifiers),
        (KeyCode::Char('+'), KeyModifiers::CONTROL)
    );
    assert_eq!(parse_key("A").unwrap().code, KeyCode::Char('A'));
    assert_eq!(parse_key("f12").unwrap().code, KeyCode::F(12));
    assert_eq!(parse_key("space").unwrap().code, KeyCode::Char(' '));
    for bad in ["", "f25", "hyper+a", "nosuchkey", "a+"] {
        assert!(parse_key(bad).is_err(), "{bad:?} parsed");
    }
}

#[test]
fn a_click_is_a_move_a_press_and_a_release() {
    let click = Input::Mouse {
        action: MouseAction::Click,
        x: 1,
        y: 2,
        button: Default::default(),
    };
    let events = click.events().unwrap();
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|e| matches!(e, Event::Mouse(m) if (m.column, m.row) == (1, 2)))
    );
    let text = Input::Text { text: "ab".into() }.events().unwrap();
    assert_eq!(text.len(), 2);
}

#[test]
fn inputs_read_from_their_json_form() {
    let inputs: Vec<Input> = serde_json::from_str(
        r#"[{"type":"key","key":"tab"},{"type":"mouse","action":"wheel-down","x":3,"y":4},
            {"type":"resize","width":80,"height":24},{"type":"paste","text":"x"}]"#,
    )
    .unwrap();
    assert_eq!(inputs.len(), 4);
    assert!(serde_json::from_str::<Input>(r#"{"type":"key","key":"a","extra":1}"#).is_err());
}

// ── grid ──

#[test]
fn runs_tile_every_row_exactly() {
    let s = open("plain");
    let g = grid(&s);
    assert_eq!((g.width, g.height), (20, 4));
    for runs in &g.rows {
        let mut x = 0;
        for r in runs {
            assert_eq!(r.x, x, "runs are contiguous");
            assert!(r.w > 0);
            x += r.w;
        }
        assert_eq!(x, 20, "runs cover the row");
    }
    assert_eq!(g.row_text(0), format!("{:<20}", "hello"));
    let hello = &g.rows[0][0];
    assert_eq!(
        (hello.text.as_str(), hello.fg),
        ("hello", ColorValue::Rgb(0xc0, 0xc0, 0xc0))
    );
}

#[test]
fn a_wide_glyph_is_one_glyph_over_two_cells() {
    let mut buf = rdom_tui::Buffer::empty(rdom_tui::Rect::new(0, 0, 4, 1));
    buf.set_string(0, 0, "中a", rdom_tui::Style::default());
    let g = Grid::from_buffer(&buf, ColorDepth::TrueColor);
    let runs = &g.rows[0];
    assert_eq!(runs.len(), 1);
    assert_eq!((runs[0].text.as_str(), runs[0].w), ("中a ", 4));
}

#[test]
fn attributes_and_shown_colors_are_recorded() {
    let mut buf = rdom_tui::Buffer::empty(rdom_tui::Rect::new(0, 0, 2, 1));
    let style = rdom_tui::Style::default()
        .fg(Color::Rgb(250, 10, 10))
        .add_modifier(rdom_tui::Modifier::BOLD | rdom_tui::Modifier::UNDERLINED);
    buf.set_string(0, 0, "x", style);
    let true_color = Grid::from_buffer(&buf, ColorDepth::TrueColor);
    let x = &true_color.rows[0][0];
    assert_eq!(x.mods, vec![Attr::Bold, Attr::Underline]);
    assert_eq!(x.fg_shown, None, "truecolor shows what was painted");
    let ansi16 = Grid::from_buffer(&buf, ColorDepth::Ansi16);
    assert!(matches!(
        ansi16.rows[0][0].fg_shown,
        Some(ColorValue::Ansi(_))
    ));
}

// ── text view ──

#[test]
fn the_text_view_shows_glyphs_then_keyed_layers() {
    let s = open("plain");
    let g = grid(&s);
    let glyphs = text(&g, TextOptions::GLYPHS);
    assert!(glyphs.starts_with("hello\n"), "{glyphs}");
    assert!(!glyphs.contains("──"), "no layers asked for");
    let all = text(&g, TextOptions::ALL);
    assert!(all.contains("── background ──\n"), "{all}");
    assert!(all.contains("── foreground ──\naaaaa\n"), "{all}");
    assert!(all.contains("a #c0c0c0\n"), "{all}");
    assert!(
        all.contains(" #224466\n"),
        "the button's background is keyed: {all}"
    );
}

// ── session ──

#[test]
fn steps_before_open_fail_with_not_open() {
    let mut s = Session::new(Page);
    assert!(matches!(s.advance(1), Err(SessionError::NotOpen)));
    assert!(matches!(
        s.capture(&CaptureRequest::default()),
        Err(SessionError::NotOpen)
    ));
}

#[test]
fn an_unknown_fixture_is_refused_with_the_known_ones() {
    let mut s = Session::new(Page);
    match s.open(small(), Some("nope")) {
        Err(SessionError::UnknownFixture { known, .. }) => assert!(known.contains(&"plain".into())),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_click_changes_cells_and_reports_where() {
    let mut s = open("plain");
    let before = s
        .capture(&CaptureRequest::default())
        .unwrap()
        .meta
        .grid_hash;
    let click = Input::Mouse {
        action: MouseAction::Click,
        x: 0,
        y: 1,
        button: Default::default(),
    };
    let change = s.input(&[click]).unwrap();
    assert!(change.cells_changed > 0);
    assert_ne!(change.grid_hash, before);
    assert_eq!(grid(&s).row_text(0).trim_end(), "hello!");
    let [_, y, _, _] = change.bounds.unwrap();
    assert_eq!(y, 0, "the text row changed");
}

#[test]
fn an_invalid_input_applies_none_of_the_inputs() {
    let mut s = open("plain");
    let before = grid(&s);
    let click = Input::Mouse {
        action: MouseAction::Click,
        x: 0,
        y: 1,
        button: Default::default(),
    };
    let bad = Input::Key {
        key: "nosuchkey".into(),
    };
    assert!(matches!(
        s.input(&[click, bad]),
        Err(SessionError::InvalidInput(_))
    ));
    assert_eq!(grid(&s), before);
}

#[test]
fn advance_moves_the_virtual_clock() {
    let mut s = open("plain");
    s.advance(250).unwrap();
    let c = s.advance(50).unwrap();
    assert_eq!(c.time_ms, 300);
    assert_eq!(c.cells_changed, 0, "nothing animates");
    assert_eq!(
        s.capture(&CaptureRequest::default()).unwrap().meta.time_ms,
        300
    );
}

#[test]
fn a_resize_changes_the_grid_size() {
    let mut s = open("plain");
    s.input(&[Input::Resize {
        width: 30,
        height: 6,
    }])
    .unwrap();
    let g = grid(&s);
    assert_eq!((g.width, g.height), (30, 6));
}

#[test]
fn a_panic_while_building_closes_the_session() {
    let mut s = Session::new(Page);
    assert!(matches!(
        s.open(small(), Some("panic-build")),
        Err(SessionError::AppPanicked(m)) if m.contains("boom while building")
    ));
    assert!(!s.is_open());
}

#[test]
fn a_panic_in_a_listener_closes_the_session() {
    let mut s = open("panic-click");
    let click = Input::Mouse {
        action: MouseAction::Click,
        x: 0,
        y: 1,
        button: Default::default(),
    };
    assert!(matches!(
        s.input(&[click]),
        Err(SessionError::AppPanicked(m)) if m.contains("boom in a listener")
    ));
    assert!(!s.is_open());
    s.open(small(), Some("plain")).unwrap();
    assert!(s.is_open(), "the session opens again");
}

#[test]
fn an_app_of_the_wrong_size_is_refused() {
    let mut s = Session::new(Page);
    assert!(
        matches!(s.open(small(), Some("wrong-size")), Err(SessionError::Build(m)) if m.contains("10×5"))
    );
}

#[test]
fn the_environment_overrides_the_apps_own_settings() {
    // The app builds at its own depth; the session runs it at the
    // environment's.
    struct Sixteen;
    impl CaptureApp for Sixteen {
        fn build(
            &self,
            env: &Environment,
            _: Option<&str>,
        ) -> Result<App<TestBackend>, Box<dyn Error>> {
            Ok(Page
                .build(env, Some("plain"))?
                .with_color_depth(ColorDepth::Ansi16))
        }
    }
    let mut s = Session::new(Sixteen);
    s.open(small(), None).unwrap();
    assert_eq!(s.app().unwrap().color_depth(), ColorDepth::TrueColor);
    let env = Environment {
        color_depth: Depth::Ansi256,
        ..small()
    };
    s.open(env, None).unwrap();
    assert_eq!(s.app().unwrap().color_depth(), ColorDepth::Ansi256);
}

#[test]
fn an_invalid_environment_is_refused() {
    let mut s = Session::new(Page);
    let env = Environment {
        viewport: Viewport {
            width: 0,
            height: 3,
        },
        ..Environment::default()
    };
    assert!(matches!(
        s.open(env, None),
        Err(SessionError::InvalidEnvironment(_))
    ));
}

#[test]
fn the_same_steps_give_byte_identical_captures() {
    let run = || {
        let mut s = open("plain");
        s.input(&[
            Input::Key { key: "tab".into() },
            Input::Key {
                key: "enter".into(),
            },
        ])
        .unwrap();
        s.advance(1000).unwrap();
        serde_json::to_string(
            &s.capture(&CaptureRequest::with_layers([Layer::Grid]))
                .unwrap(),
        )
        .unwrap()
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    assert!(
        a.contains("hello!"),
        "tab focused the button and enter clicked it: {a}"
    );
}

#[test]
fn environments_read_partially_from_json() {
    let env: Environment =
        serde_json::from_str(r#"{"color_depth":"16","viewport":{"width":80,"height":24}}"#)
            .unwrap();
    assert_eq!(env.color_depth, Depth::Ansi16);
    assert_eq!(
        env.viewport,
        Viewport {
            width: 80,
            height: 24
        }
    );
    assert_eq!(env.animation_fps, 60, "unnamed fields keep their defaults");
    assert!(serde_json::from_str::<Environment>(r#"{"colour_depth":"16"}"#).is_err());
}

// ── protocol ──

fn call<A: CaptureApp>(s: &mut Session<A>, line: &str) -> serde_json::Value {
    let r = handle_line(s, line).expect("a request gets a response");
    serde_json::to_value(r).unwrap()
}

#[test]
fn every_listed_method_is_answered_and_nothing_else() {
    let mut s = Session::new(Page);
    for m in METHODS {
        let r = call(
            &mut s,
            &format!(r#"{{"jsonrpc":"2.0","id":1,"method":"{}"}}"#, m.name),
        );
        assert_ne!(
            r["error"]["code"],
            code::METHOD_NOT_FOUND,
            "{} is listed but not answered",
            m.name
        );
    }
    let r = call(&mut s, r#"{"jsonrpc":"2.0","id":1,"method":"teleport"}"#);
    assert_eq!(r["error"]["code"], code::METHOD_NOT_FOUND);
}

#[test]
fn describe_lists_methods_fixtures_and_the_default_environment() {
    let mut s = Session::new(Page);
    let r = call(&mut s, r#"{"jsonrpc":"2.0","id":7,"method":"describe"}"#);
    assert_eq!(r["id"], 7);
    let result = &r["result"];
    assert_eq!(result["schema"], crate::SCHEMA);
    assert_eq!(result["methods"].as_array().unwrap().len(), METHODS.len());
    assert_eq!(result["fixtures"][0]["name"], "plain");
    assert_eq!(result["default_env"]["viewport"]["width"], 120);
}

/// The protocol's surface. A change here is a change for every client: say it
/// in the CHANGELOG.
#[test]
fn the_methods_and_the_environment_are_pinned() {
    let names: Vec<&str> = METHODS.iter().map(|m| m.name).collect();
    assert_eq!(
        names.join(" "),
        "describe open input advance navigate settle capture report mark diff whatif matrix \
         stress mockup audit film replay follow outline explain query edit force reset patch \
         reload close"
    );
    assert_eq!(
        serde_json::to_string(&Environment::default()).unwrap(),
        concat!(
            r#"{"viewport":{"width":120,"height":40},"color_depth":"truecolor","#,
            r#""color_scheme":"dark","sgr":"extended","images":"half-blocks","#,
            r#""reduced_motion":false,"reduced_transparency":false,"#,
            r#""contrast":"no-preference","forced_colors":false,"animation_fps":60,"#,
            r#""location":null}"#
        )
    );
}

#[test]
fn a_session_runs_end_to_end_over_the_protocol() {
    let mut s = Session::new(Page);
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"open","params":{"fixture":"plain","env":{"viewport":{"width":20,"height":4}}}}"#,
    );
    assert!(
        r["result"]["grid_hash"]
            .as_str()
            .unwrap()
            .starts_with("fnv1a64:"),
        "{r}"
    );
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"input","params":{"inputs":[{"type":"mouse","action":"click","x":0,"y":1}]}}"#,
    );
    assert!(r["result"]["cells_changed"].as_u64().unwrap() > 0, "{r}");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":3,"method":"capture","params":{"text":{"bg":false}}}"#,
    );
    assert!(
        r["result"]["text"]
            .as_str()
            .unwrap()
            .starts_with("hello!\n"),
        "{r}"
    );
    assert!(
        r["result"].get("grid").is_none(),
        "the grid only when asked for"
    );
    assert_eq!(r["result"]["schema"], crate::SCHEMA);
    let r = call(&mut s, r#"{"jsonrpc":"2.0","id":4,"method":"close"}"#);
    assert!(r["result"].is_object());
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":5,"method":"advance","params":{"ms":1}}"#,
    );
    assert_eq!(r["error"]["code"], code::NOT_OPEN);
}

#[test]
fn malformed_requests_get_the_right_errors() {
    let mut s = Session::new(Page);
    assert_eq!(
        call(&mut s, "{not json")["error"]["code"],
        code::PARSE_ERROR
    );
    assert_eq!(call(&mut s, "[]")["error"]["code"], code::INVALID_REQUEST);
    assert_eq!(
        call(&mut s, r#"{"jsonrpc":"1.0","id":1,"method":"describe"}"#)["error"]["code"],
        code::INVALID_REQUEST
    );
    assert_eq!(
        call(
            &mut s,
            r#"{"jsonrpc":"2.0","id":1,"method":"advance","params":{"seconds":1}}"#
        )["error"]["code"],
        code::INVALID_PARAMS
    );
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"open","params":{"fixture":"x"}}"#,
    );
    assert_eq!(r["error"]["code"], code::UNKNOWN_FIXTURE);
    assert!(r["error"]["data"]["known"].as_array().is_some());
}

#[test]
fn notifications_and_blank_lines_get_no_response() {
    let mut s = Session::new(Page);
    assert!(handle_line(&mut s, "").is_none());
    assert!(
        handle_line(
            &mut s,
            r#"{"jsonrpc":"2.0","method":"open","params":{"fixture":"plain"}}"#
        )
        .is_none()
    );
    assert!(s.is_open(), "the notification ran");
}

// ── review follow-ups (phase 1) ──

#[test]
fn typing_sends_what_a_terminal_sends() {
    let events = Input::Text {
        text: "aB\n\t".into(),
    }
    .events()
    .unwrap();
    let keys: Vec<_> = events
        .iter()
        .map(|e| match e {
            Event::Key(k) => (k.code, k.modifiers),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        keys,
        [
            (KeyCode::Char('a'), KeyModifiers::empty()),
            (KeyCode::Char('B'), KeyModifiers::SHIFT),
            (KeyCode::Enter, KeyModifiers::empty()),
            (KeyCode::Tab, KeyModifiers::empty()),
        ]
    );
    assert!(
        Input::Text {
            text: "\u{7}".into()
        }
        .events()
        .is_err()
    );
}

#[test]
fn cells_that_join_when_resplit_keep_their_glyphs() {
    // Two regional indicators in two cells: their text re-segments into
    // one two-cell flag, so the run keeps each cell's glyph.
    let mut buf = rdom_tui::Buffer::empty(rdom_tui::Rect::new(0, 0, 3, 1));
    buf.set_symbol(0, 0, "🇫", rdom_tui::Style::default());
    buf.set_symbol(1, 0, "🇮", rdom_tui::Style::default());
    let g = Grid::from_buffer(&buf, ColorDepth::TrueColor);
    let run = &g.rows[0][0];
    assert_eq!(run.cells(), ["🇫", "🇮", " "]);
    assert!(run.glyphs.is_some());
    let plain = Grid::from_buffer(
        &rdom_tui::Buffer::empty(rdom_tui::Rect::new(0, 0, 3, 1)),
        ColorDepth::TrueColor,
    );
    assert!(plain.rows[0][0].glyphs.is_none(), "only where needed");
}

#[test]
fn key_layers_show_the_colors_the_terminal_shows() {
    let mut buf = rdom_tui::Buffer::empty(rdom_tui::Rect::new(0, 0, 1, 1));
    buf.set_string(
        0,
        0,
        "x",
        rdom_tui::Style::default().bg(Color::Rgb(250, 10, 10)),
    );
    let g = Grid::from_buffer(&buf, ColorDepth::Ansi16);
    let t = text(&g, TextOptions::default());
    assert!(t.contains("a ansi:"), "{t}");
}

#[test]
fn the_grid_hash_is_pinned_to_its_encoding() {
    // The encoding is the hash's contract: a change here is a change of
    // every stored hash, so it must be deliberate.
    let mut buf = rdom_tui::Buffer::empty(rdom_tui::Rect::new(0, 0, 2, 1));
    buf.set_string(
        0,
        0,
        "hi",
        rdom_tui::Style::default().fg(Color::Rgb(1, 2, 3)),
    );
    let g = Grid::from_buffer(&buf, ColorDepth::TrueColor);
    assert_eq!(crate::capture::grid_hash(&g), "fnv1a64:15e342e075b1afd0");
}

#[test]
fn a_null_id_is_answered() {
    let mut s = Session::new(Page);
    let r = call(&mut s, r#"{"jsonrpc":"2.0","id":null,"method":"describe"}"#);
    assert!(r["id"].is_null());
    assert!(r["result"].is_object());
}

// ── owners, boxes, nodes (phase 2) ──

#[test]
fn owners_say_which_elements_paint_decided_each_cell() {
    let s = open("plain");
    let c = s
        .capture(&CaptureRequest::with_layers([Layer::Owners]))
        .unwrap();
    let owners = c.owners.unwrap();
    let nodes = c
        .nodes
        .expect("a layer that names elements brings the nodes table");
    for runs in &owners.rows {
        let mut x = 0;
        for r in runs {
            assert_eq!(r.x, x, "owner runs tile the row");
            x += r.w;
        }
        assert_eq!(x, 20);
    }
    let hello = &owners.rows[0][0];
    assert_eq!((hello.part.as_str(), hello.w), ("text", 5));
    assert_eq!(nodes[hello.node.as_ref().unwrap()].tag, "p");
    let button = owners.rows[1]
        .iter()
        .find(|r| r.node.as_ref().is_some_and(|n| nodes[n].tag == "button"))
        .expect("the button painted row 1");
    assert_eq!(
        button.part, "pseudo:before",
        "the UA bracket `[ ` is the button's ::before: {button:?}"
    );
}

#[test]
fn boxes_place_every_element_and_nodes_name_them() {
    let s = open("plain");
    let c = s
        .capture(&CaptureRequest::with_layers([Layer::Boxes]))
        .unwrap();
    let boxes = c.boxes.unwrap();
    let nodes = c.nodes.unwrap();
    let p = nodes
        .iter()
        .find(|(_, n)| n.tag == "p")
        .map(|(k, _)| k)
        .unwrap();
    assert_eq!(boxes[p].border, [0, 0, 20, 1]);
    assert_eq!(nodes[p].path, "p");
    let b = nodes
        .iter()
        .find(|(_, n)| n.tag == "button")
        .map(|(k, _)| k)
        .unwrap();
    assert_eq!(boxes[b].border[1], 1, "the button is on row 1");
}

#[test]
fn the_text_view_keys_owners_by_element_and_part() {
    let mut s = Session::new(Page);
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"open","params":{"fixture":"plain","env":{"viewport":{"width":20,"height":4}}}}"#,
    );
    assert!(r["result"].is_object());
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"capture","params":{"text":{"bg":false,"owners":true}}}"#,
    );
    let text = r["result"]["text"].as_str().unwrap();
    assert!(text.contains("── owners ──\naaaaa"), "{text}");
    assert!(text.contains("a text p (#"), "{text}");
    assert!(
        r["result"].get("owners").is_none(),
        "the layer only for the text view"
    );
    assert!(r["result"].get("nodes").is_none());
}

#[test]
fn nodes_keep_document_order_and_paths_escape_their_names() {
    struct Many;
    impl CaptureApp for Many {
        fn build(
            &self,
            env: &Environment,
            _: Option<&str>,
        ) -> Result<App<TestBackend>, Box<dyn Error>> {
            let mut dom = TuiDom::new();
            let root = dom.root();
            for i in 0..12 {
                let p = dom.create_element("p");
                dom.set_attribute(p, "class", &format!("n{i} a:b"))?;
                dom.append_child(root, p)?;
            }
            Ok(env.app(dom, rdom_tui::Stylesheet::new())?)
        }
    }
    let mut s = Session::new(Many);
    s.open(small(), None).unwrap();
    let c = s
        .capture(&CaptureRequest::with_layers([Layer::Nodes]))
        .unwrap();
    let nodes = c.nodes.unwrap();
    let classes: Vec<String> = nodes
        .iter()
        .map(|(_, n)| {
            n.classes
                .iter()
                .find(|c| c.starts_with('n'))
                .unwrap()
                .clone()
        })
        .collect();
    let expected: Vec<String> = (0..12).map(|i| format!("n{i}")).collect();
    assert_eq!(classes, expected, "document order, not key order");
    let json = serde_json::to_string(&nodes).unwrap();
    let back: crate::capture::NodeMap<crate::capture::NodeInfo> =
        serde_json::from_str(&json).unwrap();
    assert_eq!(back, nodes, "the order survives a round trip");
    assert!(
        nodes.iter().next().unwrap().1.path.contains(".a\\:b"),
        "{json}"
    );
}

#[test]
fn owners_look_through_a_groups_layer() {
    struct Faded;
    impl CaptureApp for Faded {
        fn build(
            &self,
            env: &Environment,
            _: Option<&str>,
        ) -> Result<App<TestBackend>, Box<dyn Error>> {
            let mut dom = TuiDom::new();
            let root = dom.root();
            let g = dom.create_element("div");
            dom.set_attribute(g, "class", "g")?;
            let p = dom.create_element("p");
            let t = dom.create_text_node("ghost");
            dom.append_child(p, t)?;
            dom.append_child(g, p)?;
            dom.append_child(root, g)?;
            Ok(env.app(
                dom,
                rdom_css::from_css(".g { opacity: 0.5; color: #00ff00; }"),
            )?)
        }
    }
    let mut s = Session::new(Faded);
    s.open(small(), None).unwrap();
    let c = s
        .capture(&CaptureRequest::with_layers([Layer::Owners]))
        .unwrap();
    let nodes = c.nodes.unwrap();
    let run = &c.owners.unwrap().rows[0][0];
    assert_eq!((run.part.as_str(), run.w), ("text", 5));
    assert_eq!(nodes[run.node.as_deref().unwrap()].tag, "p");
    assert_eq!(
        nodes[run.via.as_deref().unwrap()].classes,
        ["g"],
        "through the group's layer"
    );
    assert!(c.meta.warnings.is_empty(), "{:?}", c.meta.warnings);
}

// ── outline, explain, query (phase 3) ──

fn opened() -> Session<Page> {
    let mut s = Session::new(Page);
    call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"open","params":{"fixture":"plain","env":{"viewport":{"width":20,"height":4}}}}"#,
    );
    s
}

#[test]
fn the_outline_names_the_button_where_it_is() {
    let mut s = opened();
    let r = call(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"outline"}"#);
    let outline = r["result"]["outline"].as_array().unwrap();
    let button = outline
        .iter()
        .find(|n| n["role"] == "button")
        .expect("the button");
    assert_eq!(button["name"], "go");
    assert_eq!(button["rect"][1], 1);
}

#[test]
fn explain_at_a_cell_traces_its_paint_and_its_color() {
    let mut s = opened();
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"explain","params":{"at":[1,0]}}"#,
    );
    let e = &r["result"];
    assert_eq!(e["cell"]["glyph"], "e", "{e}");
    assert_eq!(e["target"]["tag"], "p");
    assert_eq!(e["target"]["part"], "text");
    let color = e["style"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["property"] == "color")
        .unwrap();
    assert_eq!(color["from"], "declared");
    assert_eq!(color["declaration"]["selector"], "p");
    assert!(
        e["paint"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["part"] == "text")
    );
}

#[test]
fn explain_an_element_by_selector_lists_its_declarations() {
    let mut s = opened();
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"explain","params":{"select":"button","properties":["background-color","color"]}}"#,
    );
    let style = r["result"]["style"].as_array().unwrap();
    assert_eq!(style[0]["property"], "background-color");
    assert_eq!(
        style[0]["value"], "rgb(34, 68, 102)",
        "as CSSOM serializes it"
    );
    let color = &style[1];
    assert!(["declared", "inherited", "initial"].contains(&color["from"].as_str().unwrap()));
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":3,"method":"explain","params":{"select":"nope"}}"#,
    );
    assert_eq!(r["error"]["code"], code::INVALID_PARAMS);
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":4,"method":"explain","params":{"at":[0,0],"select":"p"}}"#,
    );
    assert_eq!(
        r["error"]["code"],
        code::INVALID_PARAMS,
        "exactly one target"
    );
}

#[test]
fn queries_find_by_selector_color_rect_and_text() {
    let mut s = opened();
    let q = |s: &mut Session<Page>, params: &str| {
        call(
            s,
            &format!(r#"{{"jsonrpc":"2.0","id":2,"method":"query","params":{params}}}"#),
        )["result"]["found"]
            .as_array()
            .unwrap()
            .clone()
    };
    let by_sel = q(&mut s, r#"{"selector":"p"}"#);
    assert_eq!(by_sel.len(), 1);
    let by_color = q(&mut s, r##"{"color":"#c0c0c0"}"##);
    assert!(
        by_color.iter().any(|f| f["by"] == "fg" && f["cells"] == 5),
        "{by_color:?}"
    );
    let in_rect = q(&mut s, r#"{"rect":[0,1,4,1]}"#);
    assert!(
        in_rect
            .iter()
            .all(|f| f["path"].as_str().unwrap().ends_with("button")),
        "{in_rect:?}"
    );
    let by_text = q(&mut s, r#"{"text":"llo"}"#);
    assert_eq!(by_text[0]["at"], serde_json::json!([2, 0]));
}

#[test]
fn a_budget_cuts_an_answer_and_says_where() {
    let mut s = opened();
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"explain","params":{"select":"button","detail":"full","budget":40}}"#,
    );
    let e = &r["result"];
    assert!(e["truncated"].is_object(), "{e}");
}

// ── phase 3 review follow-ups ──

/// A fixture app: `markup` styled by `css`.
struct Markup(&'static str, &'static str);

impl CaptureApp for Markup {
    fn build(
        &self,
        env: &Environment,
        _: Option<&str>,
    ) -> Result<App<TestBackend>, Box<dyn Error>> {
        let mut dom = TuiDom::new();
        let root = dom.root();
        rdom_parser::parse_into(&mut dom, self.0, root)?;
        Ok(env.app(dom, rdom_css::from_css_at(self.1, "t.css"))?)
    }
}

fn markup_session(markup: &'static str, css: &'static str) -> Session<Markup> {
    let mut s = Session::new(Markup(markup, css));
    s.open(Environment::default().with_viewport(30, 6), None)
        .unwrap();
    s
}

fn explain_prop(s: &mut Session<Markup>, select: &str, prop: &str) -> serde_json::Value {
    let line = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "explain",
        "params": {"select": select, "properties": [prop]}})
    .to_string();
    let r = serde_json::to_value(handle_line(s, &line).unwrap()).unwrap();
    assert!(r.get("error").is_none(), "{r}");
    r["result"]["style"][0].clone()
}

#[test]
fn keywords_resolve_to_what_they_mean() {
    let mut s = markup_session(
        r#"<div class="p"><p class="i">x</p><button class="r">b</button></div>"#,
        ".p { color: #102030; }\n.i { color: inherit; }\n.r { color: revert; }",
    );
    let i = explain_prop(&mut s, ".i", "color");
    assert_eq!(
        (i["from"].as_str(), i["keyword"].as_str()),
        (Some("inherited"), Some("inherit")),
        "{i}"
    );
    assert_eq!(i["declaration"]["selector"], ".p");
    let r = explain_prop(&mut s, ".r", "color");
    assert_eq!(r["from"], "reverted", "{r}");
    assert_eq!(r["declaration"]["origin"], "ua");
    assert_eq!(r["keyword"], "revert");
}

#[test]
fn a_registered_property_that_does_not_inherit_is_initial_below() {
    let mut s = markup_session(
        r#"<div class="p"><p class="c">x</p></div>"#,
        "@property --x { syntax: '*'; inherits: false; }\n.p { --x: 3; --y: 4; }",
    );
    assert_eq!(explain_prop(&mut s, ".c", "--x")["from"], "initial");
    let y = explain_prop(&mut s, ".c", "--y");
    assert_eq!(y["from"], "inherited", "{y}");
    assert_eq!(y["computed"], "4");
}

#[test]
fn a_details_slot_is_named_not_skipped() {
    let mut s = markup_session(
        r#"<details open class="d"><summary>s</summary><p class="in">x</p></details>"#,
        ".d::details-content { color: #00ff00; }",
    );
    let c = explain_prop(&mut s, ".in", "color");
    assert_eq!(c["from"], "inherited", "{c}");
    assert!(
        c["note"].as_str().unwrap().contains("::details-content"),
        "{c}"
    );
}

#[test]
fn text_after_a_wide_glyph_is_found_at_its_cell() {
    let mut s = markup_session(r#"<p>中a</p>"#, "");
    let r = call_m(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"query","params":{"text":"a"}}"#,
    );
    assert_eq!(
        r["result"]["found"][0]["at"],
        serde_json::json!([2, 0]),
        "{r}"
    );
    let r = call_m(
        &mut s,
        r#"{"jsonrpc":"2.0","id":3,"method":"explain","params":{"select":"p","properties":["colour"]}}"#,
    );
    assert_eq!(
        r["error"]["code"],
        code::INVALID_PARAMS,
        "unknown properties are refused"
    );
}

fn call_m(s: &mut Session<Markup>, line: &str) -> serde_json::Value {
    serde_json::to_value(handle_line(s, line).unwrap()).unwrap()
}

#[test]
fn the_outline_scopes_headers_and_names_by_labelledby_first() {
    let mut s = markup_session(
        r#"<header>top</header><article><header>card</header><h2 id="t">Title</h2><nav aria-label="a" aria-labelledby="t">x</nav></article><img alt="logo">"#,
        "",
    );
    let r = call_m(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"outline","params":{"detail":"full"}}"#,
    );
    let text = r["result"].to_string();
    assert_eq!(
        text.matches("\"banner\"").count(),
        1,
        "only the page's header: {text}"
    );
    assert!(
        text.contains(r#""name":"Title","node""#) || text.contains(r#""name":"Title""#),
        "{text}"
    );
    let nav = r["result"]["outline"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "article")
        .unwrap()["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["role"] == "navigation")
        .unwrap()
        .clone();
    assert_eq!(nav["name"], "Title", "aria-labelledby wins over aria-label");
}

#[test]
fn delivering_inspector_events_is_reserved_and_refused() {
    let mut s = Session::new(Page);
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"open","params":{"fixture":"plain","inspector_events":"deliver"}}"#,
    );
    assert_eq!(r["error"]["code"], code::INVALID_PARAMS);
    assert!(r["error"]["message"].as_str().unwrap().contains("reserved"));
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"open","params":{"fixture":"plain","inspector_events":"suppress"}}"#,
    );
    assert!(r["result"].is_object(), "{r}");
}

// ── the png view (phase 5) ──

#[test]
fn a_png_view_is_drawn_with_the_profile_and_scale_asked_for() {
    let mut s = open("plain");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"capture","params":{"png":{"profile":"xterm-light","scale":2}}}"#,
    );
    let png = &r["result"]["png"];
    assert_eq!(png["profile"], "xterm-light", "{r}");
    assert_eq!(png["scale"], 2);
    let (w, h) = (small().viewport.width, small().viewport.height);
    assert_eq!(png["width"], u32::from(w) * 16);
    assert_eq!(png["height"], u32::from(h) * 32);
    // The PNG signature, base64.
    assert!(
        png["base64"].as_str().unwrap().starts_with("iVBORw0KGgo"),
        "{png}"
    );
    assert!(
        r["result"].get("grid").is_none(),
        "the grid layer was not asked for"
    );
    // describe lists the profiles, the default first.
    let d = call(&mut s, r#"{"jsonrpc":"2.0","id":2,"method":"describe"}"#);
    assert_eq!(d["result"]["profiles"][0], "xterm-dark");
}

#[test]
fn a_png_view_refuses_an_unknown_profile_or_scale() {
    let mut s = open("plain");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"capture","params":{"png":{"profile":"amber"}}}"#,
    );
    let msg = r["error"]["message"].as_str().unwrap();
    assert!(msg.contains("xterm-dark"), "the known ones: {msg}");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"capture","params":{"png":{"scale":9}}}"#,
    );
    assert_eq!(r["error"]["code"], code::INVALID_PARAMS, "{r}");
}

#[test]
fn a_report_is_one_deterministic_page_with_every_elements_explanation() {
    let s = open("plain");
    let profile = crate::Profile::default_profile();
    let a = s.report(crate::Raster::new(&profile, 1).unwrap()).unwrap();
    assert_eq!(
        a,
        s.report(crate::Raster::new(&profile, 1).unwrap()).unwrap(),
        "the same frame, the same bytes"
    );
    assert!(a.starts_with("<!doctype html>"));
    assert!(a.contains("data:image/png;base64,"));
    // The embedded data: the frame's image, and the paragraph explained
    // with its winning `color` declaration.
    let data = a
        .split_once(r#"<script type="application/json" id="data">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    let d: serde_json::Value = serde_json::from_str(data).unwrap();
    assert!(d["png"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    let explained = d["explain"].as_array().unwrap();
    let p = explained
        .iter()
        .find(|e| e[1]["target"]["tag"] == "p")
        .expect("the paragraph is explained");
    let color = p[1]["style"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["property"] == "color")
        .expect("its color");
    assert_eq!(color["declaration"]["selector"], "p", "{color}");
    // Document order, as pairs: node keys are numbers.
    assert!(d["nodes"].is_array());
}

/// The JSON a report page embeds.
fn report_data(html: &str) -> serde_json::Value {
    let data = html
        .split_once(r#"<script type="application/json" id="data">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    serde_json::from_str(data).unwrap()
}

#[test]
fn a_reports_data_cannot_close_or_hide_its_script() {
    // App text that would end the data element early, or open an escaped
    // comment that keeps both scripts from ever closing.
    let s = markup_session(
        r#"<p class="x">&lt;/script&gt;&lt;!--&lt;script&gt;</p>"#,
        "",
    );
    let p = crate::Profile::default_profile();
    let html = s.report(crate::Raster::new(&p, 1).unwrap()).unwrap();
    assert_eq!(
        html.matches("</script>").count(),
        2,
        "the data's and the code's"
    );
    assert!(!html.contains("<!--"));
    // The text comes back whole from the data.
    let d = report_data(&html);
    let rows = d["grid"]["rows"].to_string();
    assert!(rows.contains("</script><!--<script>"), "{rows}");
}

#[test]
fn a_reports_owners_carry_the_layer_the_page_reads() {
    // A cell reached through an `opacity` layer: its owner run names the
    // layer as `via`, the field the page's script reads (`views::html`).
    let s = markup_session(
        r#"<div class="fade"><p>hi</p></div>"#,
        ".fade { opacity: 0.5; } p { color: #ffffff; background: #000080; }",
    );
    let p = crate::Profile::default_profile();
    let d = report_data(&s.report(crate::Raster::new(&p, 1).unwrap()).unwrap());
    let rows = d["owners"]["rows"].as_array().unwrap();
    assert!(
        rows.iter()
            .flat_map(|r| r.as_array().unwrap())
            .any(|run| run.get("via").is_some()),
        "{rows:?}"
    );
    // And the swatches' palette: the profile's 256 colors.
    assert_eq!(d["palette"].as_array().unwrap().len(), 256);
}

// ── the variant methods (phase 6) ──

#[test]
fn the_variant_methods_answer_over_the_protocol() {
    let mut s = open("plain");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"mark","params":{"name":"a"}}"#,
    );
    assert_eq!(r["result"]["marked"], "a", "{r}");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"diff","params":{"from":"a"}}"#,
    );
    assert_eq!(r["result"]["cells_changed"], 0, "{r}");
    // whatif: a new rule for every paragraph, with an image.
    let r = call(
        &mut s,
        r##"{"jsonrpc":"2.0","id":3,"method":"whatif","params":{"settle_ms":0,"png":{},"candidates":[
            {"name":"blue","steps":[{"step":"edit","target":{"new-rule":{"selector":"p"}},"property":"color","value":"#0000ff"}]}]}}"##,
    );
    let o = &r["result"]["outcomes"][0];
    assert_eq!(o["name"], "blue", "{r}");
    assert!(o["diff"]["cells_changed"].as_u64().unwrap() > 0, "{o}");
    assert!(o["png"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    // matrix: two schemes, one sheet.
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":4,"method":"matrix","params":{"settle_ms":0,"axes":[[{"color_scheme":"dark"},{"color_scheme":"light"}]]}}"#,
    );
    assert_eq!(r["result"]["variants"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["result"]["sheet"]["columns"], 2);
    assert!(
        r["result"]["sheet"]["base64"]
            .as_str()
            .unwrap()
            .starts_with("iVBORw0KGgo")
    );
}

#[test]
fn stress_and_mockup_answer_over_the_protocol() {
    let mut s = open("plain");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"stress","params":{"select":"p","rewrites":["double","empty"],"settle_ms":0}}"#,
    );
    let results = r["result"]["results"]
        .as_array()
        .unwrap_or_else(|| panic!("{r}"));
    assert_eq!(results.len(), 2);
    assert_eq!(results[1]["rewrite"], "empty");
    // The frame's own text view is a matching mockup.
    let view = crate::views::text::text(&grid(&s), crate::views::text::TextOptions::ALL);
    let line = serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "mockup", "params": {"text": view}}).to_string();
    let r = call(&mut s, &line);
    assert_eq!(r["result"]["matches"], true, "{r}");
}

#[test]
fn audit_answers_over_the_protocol() {
    let mut s = open("plain");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"audit","params":{"checks":["contrast","rhythm"],"budget":4000}}"#,
    );
    let res = &r["result"];
    assert_eq!(res["checked"], serde_json::json!(["contrast"]), "{r}");
    assert_eq!(res["not_checked"][0]["check"], "rhythm");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"audit","params":{"checks":["nope"]}}"#,
    );
    assert!(
        r["error"]["message"].as_str().unwrap().contains("nope"),
        "{r}"
    );
}

#[test]
fn film_answers_over_the_protocol() {
    let mut s = open("plain");
    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"film","params":{"ms":100,"step_ms":50,"cast":true,"filmstrip":{},"reduced_motion":false}}"#,
    );
    let res = &r["result"];
    assert_eq!(res["frames"].as_array().map(Vec::len), Some(3), "{r}");
    assert!(res["cast"].as_str().unwrap().starts_with("{\"height\""));
    assert!(
        res["filmstrip"]["base64"]
            .as_str()
            .unwrap()
            .starts_with("iVBORw0KGgo")
    );
}

// ── pictures ──

/// `#i`, 2 × 1 cells: 32 × 32 pixels, red over half-clear blue, with a white
/// bar down the left finer than a half block. The fixture names what shows
/// instead of it, or is CSS to add: `#b` is a second one, not displayed.
struct Pictures;

impl CaptureApp for Pictures {
    fn build(
        &self,
        env: &Environment,
        fixture: Option<&str>,
    ) -> Result<App<TestBackend>, Box<dyn Error>> {
        use rdom_tui::runtime::builtins::image::set_image;
        let mut dom = TuiDom::new();
        let root = dom.root();
        let img = dom.create_element("img");
        dom.set_attribute(img, "id", "i")?;
        dom.append_child(root, img)?;
        let over = dom.create_element("img");
        dom.set_attribute(over, "id", "b")?;
        dom.append_child(root, over)?;
        use rdom_tui::runtime::builtins::canvas::{set_paint, set_pixels};
        for (id, drawn) in [("c", true), ("cells", false)] {
            let canvas = dom.create_element("canvas");
            dom.set_attribute(canvas, "id", id)?;
            dom.append_child(root, canvas)?;
            match drawn {
                true => set_pixels(&mut dom, canvas, |_, px| px.fill([9, 200, 9, 255])),
                false => set_paint(&mut dom, canvas, |_, _| {}),
            }
        }
        match fixture {
            Some("no-src") => {}
            Some("no-src-alt") => dom.set_attribute(img, "alt", "words")?,
            Some("missing") => {
                dom.set_attribute(img, "alt", "words")?;
                dom.set_attribute(img, "src", "no/such/picture.png")?;
            }
            _ => {
                let row = |c: [u8; 4]| [[255; 4].repeat(8), c.repeat(24)].concat();
                let mut rgba = row([255, 0, 0, 255]).repeat(16);
                rgba.extend(row([0, 0, 255, 128]).repeat(16));
                let picture = rdom_tui::ImageData::new(32, 32, rgba)?;
                set_image(&mut dom, img, picture.clone());
                set_image(&mut dom, over, picture);
                if fixture == Some("with-alt") {
                    dom.set_attribute(img, "alt", "words")?;
                }
                if fixture == Some("cleared") {
                    dom.set_attribute(img, "alt", "words")?;
                    dom.set_attribute(img, "src", "no/such/picture.png")?;
                    rdom_tui::runtime::builtins::image::clear_image(&mut dom, img);
                }
            }
        }
        let css = "#i { display: block; width: 2; height: 1; background: #00ff00; }
            #b, canvas { display: none; }";
        let more = fixture.filter(|f| f.contains('{')).unwrap_or_default();
        Ok(env.app(dom, rdom_css::from_css(&format!("{css} {more}")))?)
    }
}

fn pictures(env: Environment, fixture: &str) -> Session<Pictures> {
    let mut s = Session::new(Pictures);
    s.open(env, Some(fixture)).unwrap();
    s
}

fn drawing_pixels() -> Environment {
    Environment {
        images: crate::Images::Pixels,
        ..small()
    }
}

/// The PNG view of `s`, as pixels.
fn shot(s: &Session<Pictures>) -> crate::raster::Image {
    let grid = s
        .capture(&CaptureRequest::with_layers([Layer::Grid]))
        .unwrap()
        .grid
        .unwrap();
    let profile = crate::profile::Profile::default_profile();
    let how = crate::raster::Raster::new(&profile, 1).unwrap();
    crate::raster::render_frame(s.app().unwrap().terminal(), &grid, how).unwrap()
}

#[test]
fn a_screenshot_draws_a_pictures_pixels_where_the_terminal_does() {
    let s = pictures(drawing_pixels(), "");
    let img = shot(&s);
    assert_eq!(img.at(3, 0), Some([255, 255, 255]));
    assert_eq!(img.at(4, 0), Some([255, 0, 0]));
    assert_eq!(img.at(15, 7), Some([255, 0, 0]));
    // Half-clear pixels show the background beneath.
    assert_eq!(img.at(3, 8), Some([255, 255, 255]));
    assert_eq!(img.at(4, 8), Some([0, 127, 128]));
    assert_eq!(img.at(15, 15), Some([0, 127, 128]));
    assert_eq!(img.at(16, 0), Some([0, 0, 0]), "past the picture");

    // The same frame, whatever the terminal shows.
    let blocks = pictures(small(), "");
    let hash = |s: &Session<Pictures>| {
        let layers = CaptureRequest::with_layers([Layer::Grid]);
        s.capture(&layers).unwrap().meta.grid_hash
    };
    assert_eq!(hash(&s), hash(&blocks));
}

/// The base64 PNG at `pointer` of `r`, decoded: its width and RGB bytes.
fn decoded(r: &serde_json::Value, pointer: &str) -> (usize, Vec<u8>) {
    let text = r
        .pointer(pointer)
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| panic!("no image at {pointer}: {r}"));
    let digit = |b: u8| match b {
        b'A'..=b'Z' => b - b'A',
        b'a'..=b'z' => b - b'a' + 26,
        b'0'..=b'9' => b - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut bytes = Vec::new();
    for four in text.trim_end_matches('=').as_bytes().chunks(4) {
        let n = four.iter().fold(0u32, |n, &b| n << 6 | u32::from(digit(b)));
        let n = n << (6 * (4 - four.len()));
        bytes.extend(&n.to_be_bytes()[1..four.len()]);
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().unwrap();
    let mut rgb = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgb).unwrap();
    rgb.truncate(info.buffer_size());
    (info.width as usize, rgb)
}

/// Images of several frames, and of forks, show the pixels the PNG view
/// does: `whatif`'s, each tile of `matrix`'s sheet, of `film`'s filmstrip.
#[test]
fn sheets_and_forks_draw_a_pictures_pixels() {
    let mut s = pictures(drawing_pixels(), "");
    let shown = shot(&s);
    let (w, h) = (shown.width() as usize, shown.height() as usize);
    // The frame drawn with its corner at pixel (x, y) of the image.
    let same = |(width, rgb): &(usize, Vec<u8>), (x, y): (usize, usize)| {
        (0..h).all(|dy| {
            let at = ((y + dy) * width + x) * 3;
            let row = &shown.pixels()[dy * w..(dy + 1) * w];
            rgb[at..at + w * 3] == *row.concat()
        })
    };

    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":1,"method":"whatif","params":{"settle_ms":0,"png":{},"candidates":[{"name":"as it is","steps":[]}]}}"#,
    );
    assert!(same(&decoded(&r, "/result/outcomes/0/png"), (0, 0)));

    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":2,"method":"matrix","params":{"settle_ms":0,"columns":2,"axes":[[{"color_scheme":"dark"},{"color_scheme":"light"},{"reduced_motion":true}]]}}"#,
    );
    let sheet = decoded(&r, "/result/sheet/base64");
    // A column and a row between slots, a label line over each.
    for at in [(0, 16), (w + 8, 16), (0, h + 48)] {
        assert!(same(&sheet, at), "the tile at {at:?}");
    }

    let r = call(
        &mut s,
        r#"{"jsonrpc":"2.0","id":3,"method":"film","params":{"ms":100,"step_ms":50,"filmstrip":{}}}"#,
    );
    let strip = decoded(&r, "/result/filmstrip/base64");
    for at in [(0, 16), (w + 8, 16), (0, h + 48)] {
        assert!(same(&strip, at), "the frame at {at:?}");
    }
}

#[test]
fn the_png_view_and_the_report_draw_pixels() {
    let request =
        r#"{"jsonrpc":"2.0","id":1,"method":"capture","params":{"layers":[],"png":{"scale":2}}}"#;
    let png = |env| {
        let mut s = pictures(env, "");
        let r = serde_json::to_value(handle_line(&mut s, request).unwrap()).unwrap();
        r["result"]["png"]["base64"].as_str().unwrap().to_string()
    };
    let profile = crate::profile::Profile::default_profile();
    let how = crate::raster::Raster::new(&profile, 1).unwrap();
    let s = pictures(drawing_pixels(), "");
    let wanted = crate::views::base64::base64(&shot(&s).png());
    assert!(s.report(how).unwrap().contains(&wanted));
    let blocks = pictures(
        Environment {
            images: crate::Images::HalfBlocks,
            ..small()
        },
        "",
    );
    assert!(!blocks.report(how).unwrap().contains(&wanted));
    assert_ne!(png(drawing_pixels()), png(small()));
}

/// `explain`'s `picture` for `#i`.
fn picture(env: Environment, fixture: &str) -> serde_json::Value {
    let mut s = pictures(env, fixture);
    let request = r##"{"jsonrpc":"2.0","id":1,"method":"explain","params":{"select":"#i"}}"##;
    let r = serde_json::to_value(handle_line(&mut s, request).unwrap()).unwrap();
    r["result"]["picture"].clone()
}

/// `p` shows `shows`, is `status`, and says `why`.
#[track_caller]
fn assert_picture(p: &serde_json::Value, shows: &str, status: &str, why: &str) {
    assert_eq!(
        (&p["shows"], &p["status"]),
        (&shows.into(), &status.into()),
        "{p}"
    );
    assert!(p["why"].as_str().unwrap().contains(why), "{p}");
}

#[test]
fn explain_says_what_a_picture_shows_and_why() {
    let p = picture(drawing_pixels(), "");
    let ready = serde_json::json!({"status": "ready", "pixels": [32, 32], "shows": "pixels"});
    assert_eq!(p, ready);
    // Faded, it still shows.
    let p = picture(drawing_pixels(), "#i { opacity: 0.5 }");
    assert_eq!(p, ready);

    let p = picture(small(), "");
    assert_picture(&p, "half-blocks", "ready", "images: half-blocks");
    let few = |depth| Environment {
        color_depth: depth,
        ..drawing_pixels()
    };
    let p = picture(few(Depth::Ansi16), "with-alt");
    assert_picture(&p, "alt", "ready", "16 colors");
    let p = picture(few(Depth::Ansi16), "");
    assert_picture(&p, "nothing", "ready", "16 colors");
    let p = picture(few(Depth::Ansi256), "");
    assert_picture(&p, "half-blocks", "ready", "24-bit color");
}

/// A selected picture is tinted, and shows all the same.
#[test]
fn explain_finds_a_selected_picture() {
    use rdom_tui::core_api::{Position, Selection};
    for (env, shows) in [(drawing_pixels(), "pixels"), (small(), "half-blocks")] {
        let mut s = pictures(env, "");
        let app = s.app_mut().unwrap();
        let root = app.dom().root();
        let i = app.dom().get_element_by_id("i").unwrap();
        let around = app.dom().node(i).parent_node().map_or(root, |p| p.id());
        let n = app.dom().node(around).child_nodes().count();
        let all = Selection::new(Position::new(around, 0), Position::new(around, n));
        app.dom_mut().set_selection(Some(all));
        app.advance(0).unwrap();
        let request = r##"{"jsonrpc":"2.0","id":1,"method":"explain","params":{"select":"#i"}}"##;
        let p = call(&mut s, request)["result"]["picture"].clone();
        assert_eq!(
            (&p["status"], &p["shows"]),
            (&"ready".into(), &shows.into()),
            "{p}"
        );
    }
}

/// A `<canvas>` drawn in pixels has a picture too; one drawn in cells has
/// none.
#[test]
fn explain_says_what_a_canvas_shows_and_why() {
    let explain = |env, css: &str, select: &str| {
        let mut s = pictures(env, css);
        let request = format!(
            r##"{{"jsonrpc":"2.0","id":1,"method":"explain","params":{{"select":"{select}"}}}}"##
        );
        call(&mut s, &request)["result"]["picture"].clone()
    };
    let css = "canvas { display: block; width: 3; height: 2 }";
    let p = explain(drawing_pixels(), css, "#c");
    assert_eq!(p, serde_json::json!({"status": "ready", "shows": "pixels"}));
    let p = explain(small(), css, "#c");
    assert_picture(&p, "half-blocks", "ready", "images: half-blocks");
    let few = Environment {
        color_depth: Depth::Ansi16,
        ..drawing_pixels()
    };
    let p = explain(few, css, "#c");
    assert_picture(&p, "nothing", "ready", "16 colors");
    let p = explain(drawing_pixels(), "#i { color: red }", "#c");
    assert_picture(&p, "nothing", "ready", "no box");
    assert!(explain(drawing_pixels(), css, "#cells").is_null());
}

/// Without a picture its `alt` shows, if it has one.
#[test]
fn explain_says_why_there_is_no_picture() {
    let p = picture(drawing_pixels(), "no-src");
    assert_picture(&p, "nothing", "empty", "no alt");
    let p = picture(drawing_pixels(), "no-src-alt");
    assert_picture(&p, "alt", "empty", "no src");
    let p = picture(drawing_pixels(), "missing");
    assert_picture(&p, "alt", "failed", "did not load");
    assert_eq!(p["src"], "no/such/picture.png");
    assert!(!p["error"].as_str().unwrap().is_empty());
    let p = picture(drawing_pixels(), "cleared");
    assert_picture(&p, "alt", "empty", "cleared");
}

/// The terminal is not blamed for a picture that is not to be seen, and
/// another picture's pixels are not taken for it.
#[test]
fn explain_says_a_picture_is_out_of_sight() {
    let hidden = "none of it is painted";
    for (css, why) in [
        ("#i { display: none }", "no box"),
        ("#i { visibility: hidden }", hidden),
        ("#i { opacity: 0 }", hidden),
        ("#i { width: 0 }", hidden),
        ("#i { position: absolute; top: 90 }", hidden),
        (
            "#b { display: block; position: absolute; left: 0; top: 0; width: 2; height: 1 }",
            hidden,
        ),
    ] {
        for env in [small(), drawing_pixels()] {
            let p = picture(env, css);
            assert_eq!(p["shows"], "nothing", "{css}: {p}");
            assert_picture(&p, "nothing", "ready", why);
        }
    }
}

/// Coarser than its cells, at every scale, over a light terminal's own
/// background, with text on it.
#[test]
fn a_screenshot_places_a_pictures_pixels_at_every_scale() {
    let css = "#i { width: 6; height: 3; background: none }";
    let s = pictures(drawing_pixels(), css);
    let layers = CaptureRequest::with_layers([Layer::Grid]);
    let grid = s.capture(&layers).unwrap().grid.unwrap();
    let light = crate::profile::Profile::named("xterm-light").unwrap();
    for scale in 1..=4 {
        let how = crate::raster::Raster::new(&light, scale).unwrap();
        let img = crate::raster::render_frame(s.app().unwrap().terminal(), &grid, how).unwrap();
        let at = |x: u32, y: u32| img.at(x * scale, y * scale).unwrap();
        assert_eq!(at(1, 1), [255, 255, 255], "x{scale}");
        assert_eq!(at(40, 4), [255, 0, 0], "x{scale}");
        assert_eq!(at(40, 40), [127, 127, 255], "x{scale}");
        assert_eq!(at(49, 4), [255, 255, 255], "x{scale}: past it");
    }
}
