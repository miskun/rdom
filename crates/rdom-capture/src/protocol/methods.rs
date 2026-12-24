//! Every protocol method: its parameters, its result, and the call into
//! the [`Session`]. [`METHODS`] is the list `describe` returns;
//! [`dispatch`] answers exactly the methods it lists (a test holds the two
//! together).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{PROTOCOL, RpcError, code};
use crate::app::{CaptureApp, FixtureInfo};
use crate::capture::{ColorValue, Layer, SCHEMA, node_key};
use crate::env::Environment;
use crate::input::Input;
use crate::query::{Detail, fit};
use crate::session::{CaptureRequest, Session};

/// A method's name and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct MethodInfo {
    pub name: &'static str,
    pub summary: &'static str,
}

/// Every method the session answers, in the order `describe` lists them.
pub(crate) const METHODS: &[MethodInfo] = &[
    MethodInfo {
        name: "describe",
        summary: "The protocol, the capture schema, the methods, the app's fixtures and the default environment.",
    },
    MethodInfo {
        name: "open",
        summary: "Build the app, at a screen of it if asked (env: {\"location\": \"/notes/2\"}). Params: {env?: Environment (default_env lists its fields), fixture?: string, inspector_events?: \"suppress\"}. Returns the first frame's Change.",
    },
    MethodInfo {
        name: "input",
        summary: "Apply inputs in order, each followed by its frame. Params: {inputs: [Input]}. Returns the Change.",
    },
    MethodInfo {
        name: "advance",
        summary: "Move the virtual clock. Params: {ms: integer}. Returns the Change.",
    },
    MethodInfo {
        name: "navigate",
        summary: "Go to another screen, as a link with this href would: a location (\"/notes/2/edit\") or one relative to where the app is. Params: {href: string}. Returns the Change; settle after it where pending_tasks says the screen is loading. An error with why when the app canceled it or went elsewhere; its data.location says where the app is. A capture's meta.location says so any time.",
    },
    MethodInfo {
        name: "settle",
        summary: "Wait in real time until the app's async tasks have ended, and draw what they changed; the virtual clock stands still, so advance it for a task that waits for a timer. Params: {limit_ms?: 5000, at most 60000}. Returns the Change; its pending_tasks counts the tasks that are left (absent: none).",
    },
    MethodInfo {
        name: "capture",
        summary: "Capture the current frame. Params: {layers?: [\"grid\" | \"owners\" | \"boxes\" | \"nodes\"], text?: {bg?, fg?, owners?}, png?: {profile?: name (describe lists them), scale?: 1-4}, out?: path}. Layers that name elements bring a nodes table. The png view is the frame drawn by rdom's rasterizer at the profile's cell size (8x16 per cell at scale 1), with the glyphs the font lacks listed; an <img> or a <canvas> is half blocks in it, or real pixels when opened with env {\"images\": \"pixels\"}. With out, writes <out>.json (and <out>.txt, <out>.png) and returns their paths instead of the content; without it, the png comes back as base64.",
    },
    MethodInfo {
        name: "report",
        summary: "Write the frame as one self-contained HTML page for a person: the image (as the png view draws it) with an inspector over it — hover a cell for its colors, the element whose paint it is, its boxes, and each style's winning declaration and file:line. Params: {out: path, profile?, scale?: 1-4}. Writes <out>.html; returns {file, bytes}.",
    },
    MethodInfo {
        name: "mark",
        summary: "Keep the current moment by name, for diff. Params: {name}.",
    },
    MethodInfo {
        name: "diff",
        summary: "How a marked moment differs from another mark or from now: cells changed (rows, bounds), elements added, removed, moved or resized, and declared style changes — elements matched by identity (id, then data-key, then tag/classes/position), each match saying how. Params: {from: mark, to?: mark, budget?}.",
    },
    MethodInfo {
        name: "whatif",
        summary: "Try candidate changes, each from this moment in a fork of the session (the session is left as it was): every candidate is a list of steps (edit, force, input, advance, navigate, settle), and its answer is its diff against the base after both settle, the patch its edits would make, and an image if asked. Params: {candidates: [{name, steps: [Step]}], settle_ms?: 500, png?: {profile?, scale?}, budget?}.",
    },
    MethodInfo {
        name: "matrix",
        summary: "Replay this session's steps across a cross product of environments, each axis a list of partial environments laid over the session's ({\"color_scheme\": \"light\"}, {\"viewport\": {\"width\": 60}}), and answer each variant's frame hash with a contact sheet of them all. Params: {axes: [[partial env]], settle_ms?: 500, png?: {profile?, scale?}, columns?, out?: path (writes <out>.png)}.",
    },
    MethodInfo {
        name: "stress",
        summary: "Rewrite the text of the elements a selector matches (up to 8), each rewrite in a fork of its own — double, quadruple, empty, long-word, cjk, emoji, rtl, number — and report what broke: truncated text, a box that wrapped, overflow past its parent, elements shifted, new overlaps. Params: {select: css, rewrites?: [names] (default all), settle_ms?: 500, budget?}.",
    },
    MethodInfo {
        name: "mockup",
        summary: "Compare the frame with the screen as it should be, written as a text view (glyph lines, then optional ── background ── / ── foreground ── key layers with their keys; in a key layer `.` is the default color and a space anything): the glyphs and colors that differ, and the rows whose text is there but shifted. A captured text view is its own matching mockup. Params: {text, at?: [x, y], any?: wildcard char, budget?}.",
    },
    MethodInfo {
        name: "audit",
        summary: "Check how the frame looks and works, as a terminal profile shows it: contrast (WCAG 2, APCA), truncation, occlusion, alignment, palette (near-duplicates), depth-loss, profile (meaning only an undrawn attribute carries), rhythm (with a spacing scale), focus-visible, reachability (Tab), targets, landmarks, tokens. Each finding: {check, severity, message, nodes (by identity), cells, inputs, threshold}; a check that cannot run is in not_checked with why. Params: {checks?: [names] (default all), profile?, design?: {colors?: [[name, value]], spacing?: [cells], min_contrast?, min_target?: [w, h]}, budget?}. whatif takes the same request as `audit` to rank candidates by findings fixed minus introduced.",
    },
    MethodInfo {
        name: "film",
        summary: "Step the app at a fixed virtual-clock interval over a window, in a fork (the session is left as it was), after optional inputs at its start: each frame's hash, cells changed and bytes sent; timelines of chosen cells (glyph, colors) and elements (cells painted, border box, running animations); a change heatmap; spinners (glyphs, pace); motion findings — flicker, spinner pace and width jitter, frames a link cannot carry in time, motion under prefers-reduced-motion. Params: {ms, step_ms? (default the animation frame), inputs?: [Input], cells?: [[x, y]], nodes?: [selector], link?: local|ssh|slow|{bps: n}, reduced_motion?: true, filmstrip?: {profile?, scale?}, cast?: bool, out?: path, budget?}.",
    },
    MethodInfo {
        name: "replay",
        summary: "Replay a recording an app made of itself (App::with_recorder) on the freshly opened app — at the recording's size, start location and configuration (refused, naming the difference, otherwise) — its events applied at their times on the virtual clock, every recorded frame checked; stops at the first frame drawn otherwise or at what the log marks unreplayable. Params: {log: text | path: file, until_ms?}. Returns {events, frames_checked, at_ms, divergence?: {ms, frame, recorded, replayed}, unreplayable?}.",
    },
    MethodInfo {
        name: "follow",
        summary: "Follow the recording a running app writes (App::with_recorder): replay what it added since the last call, so the session mirrors the running app — read-only, nothing reaches it — and every other method reads the mirror. Params: {path}. Returns what replay returns, for the new part.",
    },
    MethodInfo {
        name: "outline",
        summary: "The landmarks outline: landmarks, headings, lists, controls and focusable elements, nested, each with role, name, rect and state. Params: {depth?: integer, detail?: \"outline\"|\"summary\"|\"full\", budget?: tokens}. Read it first.",
    },
    MethodInfo {
        name: "explain",
        summary: "Why a cell or an element looks as it does: the cell's paint operations, the element whose paint it shows, and for each relevant property the winning declaration (value, selector, specificity, file:line), what it overrode, or the ancestor it inherits from; for an <img>, its picture: status, size, what shows (pixels, half-blocks, alt, nothing) and why. Params: one of {at: [x, y]} | {select: css} | {node: id}; properties?: [names]; detail?; budget?.",
    },
    MethodInfo {
        name: "query",
        summary: "Reverse lookups on the current frame. Params: one of {selector: css} (elements it matches) | {color: \"#rrggbb\"|\"ansi:N\"} (who paints it, fg/bg, how many cells) | {rect: [x, y, w, h]} (what is painted there) | {text: string} (where it is on screen, who painted it); budget?.",
    },
    MethodInfo {
        name: "edit",
        summary: "Change a declaration in place, as an inspector's change app code does not see, and draw. Params: {property, value (null removes), important?, and one of node: id (the rule that wins the property on that element) | rule: [sheet, index] (as explain names it) | selector: css (a new rule)}. Returns the edit (id, selector, source file:line, previous value) and the change.",
    },
    MethodInfo {
        name: "force",
        summary: "Force an element into a user-action state for the cascade only. Params: {node, state: hover|active|focus|focus-visible|focus-within, on?: bool}.",
    },
    MethodInfo {
        name: "reset",
        summary: "Undo every edit and forced state. Returns {change, dropped?}: the edits not undone because the app replaced their sheet since, with why.",
    },
    MethodInfo {
        name: "patch",
        summary: "The edits as unified diffs against the CSS files their rules are written in (exactly what each edit showed), and the edits no file can take with why. Params: {apply?: bool} (default: a dry run). apply writes every file whole and reads them back (as reload); it is refused, with nothing written, when an edit would be lost.",
    },
    MethodInfo {
        name: "reload",
        summary: "Read every App sheet parsed from one named CSS file again from that file (after a hand edit); that sheet's edits are dropped. Returns {files, dropped?, skipped?, change}: skipped lists the sheets that hold more than their file, with why.",
    },
    MethodInfo {
        name: "close",
        summary: "Close the app.",
    },
];

/// `describe`'s result.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct DescribeResult {
    pub protocol: &'static str,
    pub schema: &'static str,
    pub rdom_capture: &'static str,
    pub methods: &'static [MethodInfo],
    pub fixtures: Vec<FixtureInfo>,
    pub default_env: Environment,
    /// The terminal profiles the image views can draw with; the first is
    /// the default.
    pub profiles: Vec<String>,
    pub open: bool,
}

/// `open`'s parameters.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OpenParams {
    pub env: Environment,
    pub fixture: Option<String>,
    /// What app code is shown of the events an inspector's change causes:
    /// `"suppress"` (the default and, for now, the only policy — they are
    /// withheld and listed in each step's `suppressed_events`); `"deliver"`
    /// is reserved (`specs/CAPTURE.md` §Events caused by the inspector).
    pub inspector_events: Option<String>,
}

/// `input`'s parameters.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InputParams {
    pub inputs: Vec<Input>,
}

/// `advance`'s parameters.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AdvanceParams {
    pub ms: u64,
}

/// `navigate`'s parameters.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NavigateParams {
    pub href: String,
}

/// `settle`'s parameters.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SettleParams {
    #[serde(default = "settle_limit")]
    pub limit_ms: u64,
}

fn settle_limit() -> u64 {
    5000
}

/// `params` as `T`; absent params read as `{}`.
pub(crate) fn params<T: DeserializeOwned>(params: Option<Value>) -> Result<T, RpcError> {
    let value = params.unwrap_or_else(|| Value::Object(Default::default()));
    serde_json::from_value(value)
        .map_err(|e| RpcError::new(code::INVALID_PARAMS, format!("invalid params: {e}")))
}

/// `value` as a JSON value.
pub(crate) fn json(value: impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(value)
        .map_err(|e| RpcError::new(code::IO, format!("result does not serialize: {e}")))
}

/// Answer `method` with `p` on `session`.
pub(crate) fn dispatch<A: CaptureApp>(
    session: &mut Session<A>,
    method: &str,
    p: Option<Value>,
) -> Result<Value, RpcError> {
    match method {
        "describe" => json(DescribeResult {
            protocol: PROTOCOL,
            schema: SCHEMA,
            rdom_capture: env!("CARGO_PKG_VERSION"),
            methods: METHODS,
            fixtures: session.fixtures()?,
            default_env: Environment::default(),
            profiles: crate::profile::Profile::builtin()
                .into_iter()
                .map(|p| p.name)
                .collect(),
            open: session.is_open(),
        }),
        "open" => {
            let p: OpenParams = params(p)?;
            match p.inspector_events.as_deref() {
                None | Some("suppress") => {}
                Some("deliver") => {
                    return Err(RpcError::new(
                        code::INVALID_PARAMS,
                        "inspector_events \"deliver\" is reserved and not supported yet: an inspector's changes cause no app events (they are listed in suppressed_events)",
                    ));
                }
                Some(other) => {
                    return Err(RpcError::new(
                        code::INVALID_PARAMS,
                        format!(
                            "inspector_events: {other:?} is neither \"suppress\" nor \"deliver\""
                        ),
                    ));
                }
            }
            json(session.open(p.env, p.fixture.as_deref())?)
        }
        "input" => {
            let p: InputParams = params(p)?;
            json(session.input(&p.inputs)?)
        }
        "advance" => {
            let p: AdvanceParams = params(p)?;
            json(session.advance(p.ms)?)
        }
        "navigate" => {
            let p: NavigateParams = params(p)?;
            json(session.navigate(&p.href)?)
        }
        "settle" => {
            let p: SettleParams = params(p)?;
            json(session.settle(p.limit_ms)?)
        }
        "capture" => super::capture::capture(session, params(p)?),
        "report" => super::capture::report(session, params(p)?),
        "mark" => super::variants::mark(session, params(p)?),
        "diff" => super::variants::diff(session, params(p)?),
        "whatif" => super::variants::whatif(session, params(p)?),
        "matrix" => super::variants::matrix(session, params(p)?),
        "stress" => super::variants::stress(session, params(p)?),
        "mockup" => super::variants::mockup(session, params(p)?),
        "audit" => super::variants::audit(session, params(p)?),
        "film" => super::variants::film(session, params(p)?),
        "replay" => super::variants::replay(session, params(p)?),
        "follow" => super::variants::follow(session, params(p)?),
        "outline" => outline(session, params(p)?),
        "explain" => explain(session, params(p)?),
        "query" => query(session, params(p)?),
        "edit" => super::inspector::edit(session, p),
        "force" => super::inspector::force(session, p),
        "reset" => {
            let _: Empty = params(p)?;
            super::inspector::reset(session)
        }
        "patch" => super::inspector::patch(session, p),
        "reload" => {
            let _: Empty = params(p)?;
            super::inspector::reload(session)
        }
        "close" => {
            let _: Empty = params(p)?;
            session.close();
            Ok(Value::Object(Default::default()))
        }
        other => Err(RpcError::new(
            code::METHOD_NOT_FOUND,
            format!("no method {other:?}; call describe for the list"),
        )),
    }
}

/// A method that takes no parameters.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// `outline`'s parameters.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct OutlineParams {
    /// How deep the outline nests (default by detail: 3, 8, unlimited).
    pub depth: Option<usize>,
    pub detail: Detail,
    pub budget: Option<usize>,
}

/// `explain`'s parameters: exactly one target.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ExplainParams {
    pub at: Option<[u16; 2]>,
    pub select: Option<String>,
    pub node: Option<String>,
    /// The properties to explain (default: the ones the painted part
    /// reads, or every declared one for an element).
    pub properties: Vec<String>,
    pub detail: Detail,
    pub budget: Option<usize>,
}

/// `query`'s parameters: exactly one question.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct QueryParams {
    pub selector: Option<String>,
    pub color: Option<ColorValue>,
    pub rect: Option<[u16; 4]>,
    pub text: Option<String>,
    pub budget: Option<usize>,
}

fn invalid(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, msg)
}

/// The open app, or `NOT_OPEN`.
fn open_app<A: CaptureApp>(
    session: &Session<A>,
) -> Result<&rdom_tui::App<rdom_tui::render::TestBackend>, RpcError> {
    Ok(session.app()?)
}

fn outline<A: CaptureApp>(session: &Session<A>, p: OutlineParams) -> Result<Value, RpcError> {
    let app = open_app(session)?;
    let depth = p.depth.unwrap_or(match p.detail {
        Detail::Outline => 3,
        Detail::Summary => 8,
        _ => usize::MAX,
    });
    let (nodes, dropped) = crate::query::outline::outline(app, depth);
    let mut v = serde_json::json!({ "outline": nodes });
    if dropped > 0 {
        v["deeper"] = Value::from(dropped);
    }
    fit(&mut v, p.budget);
    Ok(v)
}

/// The node named `key` in the open app.
fn node_named<A: CaptureApp>(
    session: &Session<A>,
    key: &str,
) -> Result<rdom_tui::core_api::NodeId, RpcError> {
    let dom = open_app(session)?.dom();
    std::iter::once(dom.root())
        .chain(dom.descendants(dom.root()))
        .find(|&n| node_key(n) == key)
        .ok_or_else(|| invalid(format!("no node {key:?} in the document")))
}

fn explain<A: CaptureApp>(session: &Session<A>, p: ExplainParams) -> Result<Value, RpcError> {
    let app = open_app(session)?;
    if let Some(bad) = p.properties.iter().find(|n| {
        !n.starts_with("--")
            && !rdom_style::property_dispatch::property_names().contains(&n.as_str())
    }) {
        return Err(invalid(format!("no property {bad:?}")));
    }
    let targets = [p.at.is_some(), p.select.is_some(), p.node.is_some()];
    if targets.iter().filter(|t| **t).count() != 1 {
        return Err(invalid("explain takes exactly one of at, select, node"));
    }
    let answer = if let Some([x, y]) = p.at {
        crate::query::explain::cell(app, x, y, &p.properties, p.detail)
            .ok_or_else(|| invalid(format!("nothing is painted at ({x}, {y})")))?
    } else {
        let id = match (&p.select, &p.node) {
            (Some(sel), _) => app
                .dom()
                .query_selector_in(app.dom().root(), sel)
                .map_err(|e| invalid(format!("invalid selector {sel:?}: {e:?}")))?
                .ok_or_else(|| invalid(format!("{sel:?} matches no element")))?,
            (_, Some(key)) => node_named(session, key)?,
            _ => unreachable!("one target"),
        };
        crate::query::explain::element(
            app,
            id,
            &p.properties,
            None,
            p.detail,
            &crate::capture::identity::identities(app.dom()),
            &crate::query::explain::FramePaint::new(),
        )
    };
    let mut v = json(answer)?;
    fit(&mut v, p.budget);
    Ok(v)
}

fn query<A: CaptureApp>(session: &Session<A>, p: QueryParams) -> Result<Value, RpcError> {
    let app = open_app(session)?;
    let asked = [
        p.selector.is_some(),
        p.color.is_some(),
        p.rect.is_some(),
        p.text.is_some(),
    ];
    if asked.iter().filter(|a| **a).count() != 1 {
        return Err(invalid(
            "query takes exactly one of selector, color, rect, text",
        ));
    }
    use crate::query::find;
    let found = if let Some(sel) = &p.selector {
        find::by_selector(app, sel).map_err(invalid)?
    } else {
        let c = session.capture(&CaptureRequest::with_layers([Layer::Grid, Layer::Owners]))?;
        let (grid, owners) = (c.grid.expect("asked for"), c.owners.expect("asked for"));
        if let Some(color) = p.color {
            find::by_color(app, &grid, &owners, color)
        } else if let Some([x, y, w, h]) = p.rect {
            find::in_rect(app, &grid, &owners, rdom_tui::Rect::new(x, y, w, h))
        } else {
            find::by_text(app, &grid, &owners, p.text.as_deref().unwrap_or_default())
        }
    };
    let mut v = serde_json::json!({ "found": found });
    fit(&mut v, p.budget);
    Ok(v)
}
