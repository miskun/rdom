//! Test helpers shared by the showcase integration suite: the
//! paint-snapshot harness that pins what every demo / example paints.
//!
//! ## Snapshots
//!
//! A snapshot is a row-per-line plain-text dump of the painted
//! `Buffer`. Each row is the concatenation of cell `symbol()`s
//! left-to-right, with `is_spacer()` cells skipped so wide glyphs
//! (CJK, emoji) appear once rather than once + a blank. Trailing
//! whitespace is preserved up to the line's `Cell::EMPTY` tail and
//! trimmed at write time — the harness handles the trim so authors
//! don't have to manage trailing-space noise.
//!
//! Cell backgrounds are part of the snapshot, as a second layer after
//! the glyph rows (a key letter per cell for each distinct color, `.`
//! for the terminal default; omitted when no cell has one) — a fill is
//! what a user sees. The format is `rdom-capture`'s text view. Foreground colors and modifiers are not: style drift
//! there is caught by paint-pass unit tests.
//!
//! ### Updating snapshots
//!
//! On mismatch, the test fails and prints a unified diff. To
//! regenerate, set `UPDATE_SNAPSHOTS=1` and re-run:
//!
//! ```sh
//! UPDATE_SNAPSHOTS=1 cargo test -p rdom-showcase --test integration ua_chrome
//! ```
//!
//! Snapshots live under `crates/rdom-showcase/tests/snapshots/`. Review
//! the diff in `git diff` before committing — the diff IS the
//! visual change.

#![allow(dead_code)] // shared helpers; not every test uses every fn

use std::env;
use std::fs;
use std::path::Path;

use rdom_tui::prelude::*;
use rdom_tui::render::{Buffer, TestBackend};

/// Run the full pipeline against `viewport` and return the painted
/// `Buffer`. Equivalent to what `App::draw_if_dirty` does for one
/// frame, minus the backend write — with what the app does before it:
/// `style` attributes parsed into inline styles (`App::build` seeds
/// them, `seed_inline_styles`), and the showcase's sheet stack, the
/// shell's base sheet, then the demo's `sheet`, as the app mounts them
/// (`demo_sheet`) — so a snapshot pins what the app shows.
pub fn render(dom: &mut TuiDom, sheet: &Stylesheet, viewport: Rect) -> Buffer {
    let warnings = rdom_tui::seed_inline_styles(dom);
    assert!(warnings.is_empty(), "style attributes parse: {warnings:?}");
    let base = rdom_showcase::shell::base_stylesheet();
    dom.cascade_all(&[&base, sheet]);
    dom.layout_dom(viewport);
    let mut buf = Buffer::empty(viewport);
    dom.paint_dom(&mut buf, viewport);
    buf
}

/// Convert a painted `Buffer` to its snapshot string: `rdom-capture`'s
/// text view of it (`views::text`) — the glyph rows, then the background
/// layer, a key letter per cell for each distinct color, `.` for the
/// terminal default, with the key below — so the snapshots and a capture
/// session read one format from one source.
pub fn buffer_to_snapshot(buf: &Buffer) -> String {
    let grid = rdom_capture::Grid::from_buffer(buf, rdom_tui::ColorDepth::TrueColor);
    rdom_capture::views::text::text(&grid, rdom_capture::views::text::TextOptions::default())
}

/// Compare `actual` against the golden file at `golden_relpath`
/// (relative to `crates/rdom-showcase/tests/snapshots/`). On mismatch,
/// print a unified diff and fail. With `UPDATE_SNAPSHOTS=1` in the
/// environment, write `actual` to disk instead and pass.
pub fn assert_snapshot(actual: &str, golden_relpath: &str) {
    let snapshots_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots");
    let path = snapshots_dir.join(golden_relpath);

    let update = env::var_os("UPDATE_SNAPSHOTS").is_some();
    if update {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create snapshots dir");
        }
        fs::write(&path, actual).expect("write snapshot");
        eprintln!("snapshot updated: {}", path.display());
        return;
    }

    let expected = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "snapshot {} not found ({err}). Run with UPDATE_SNAPSHOTS=1 to create it.",
            path.display()
        );
    });

    if expected != actual {
        let diff = unified_diff(&expected, actual);
        panic!(
            "snapshot mismatch: {}\n\n{}\nRun with UPDATE_SNAPSHOTS=1 to accept the new output.",
            path.display(),
            diff
        );
    }
}

/// Tiny unified-diff helper — line-by-line, no context windowing.
/// Good enough for snapshot mismatches; the snapshot is always
/// short. Avoids pulling in a `similar` / `difference` dep.
fn unified_diff(expected: &str, actual: &str) -> String {
    let mut out = String::new();
    out.push_str("--- expected\n+++ actual\n");
    let exp_lines: Vec<&str> = expected.lines().collect();
    let act_lines: Vec<&str> = actual.lines().collect();
    let len = exp_lines.len().max(act_lines.len());
    for i in 0..len {
        match (exp_lines.get(i), act_lines.get(i)) {
            (Some(e), Some(a)) if e == a => {
                out.push_str(&format!("  {e}\n"));
            }
            (Some(e), Some(a)) => {
                out.push_str(&format!("- {e}\n"));
                out.push_str(&format!("+ {a}\n"));
            }
            (Some(e), None) => out.push_str(&format!("- {e}\n")),
            (None, Some(a)) => out.push_str(&format!("+ {a}\n")),
            (None, None) => {}
        }
    }
    out
}

/// The showcase as the binary runs it, at `href`, after its first frame.
pub fn showcase_at(href: &str, w: u16, h: u16) -> (App<TestBackend>, rdom_showcase::ShellHandles) {
    let mut dom = TuiDom::new();
    let shell = rdom_showcase::assemble(&mut dom);
    let terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    let mut app = App::with_backend(dom, rdom_showcase::shell::base_stylesheet(), terminal)
        .unwrap()
        .with_location(href)
        .unwrap();
    app.draw_if_dirty().unwrap();
    (app, shell)
}

/// Which demo is on the page, by the source shown below it: what a person
/// sees, whatever the location says. `None` for a page without a demo.
pub fn shown_demo(dom: &TuiDom, shell: rdom_showcase::ShellHandles) -> Option<usize> {
    let shown: Vec<String> = dom
        .node(shell.source_disclosure)
        .child_nodes()
        .filter(|n| n.tag_name() == Some("pre"))
        .map(|n| n.text_content())
        .collect();
    let same = |d: &&dyn rdom_showcase::Demo| shown == [d.source().markup, d.source().css];
    let mut found = (0..rdom_showcase::DEMOS.len()).filter(|&i| same(&rdom_showcase::DEMOS[i]));
    let first = found.next();
    assert_eq!(found.next(), None, "two demos with the same source");
    first
}
