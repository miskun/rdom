//! C8G-IDLE-COST — intrinsic measurement pays for floats only where one
//! is: a block container's inline sizes partition its children into
//! float runs only when it holds a float (CSS 2.1 §9.5,
//! `float::measure::block_width`).

use crate::prelude::*;
use crate::render::layout_pass::block::FLOW_RUNS;

/// A row flex container of `n` block items, each holding two paragraphs
/// (one with a float when `float`), laid out: the float-run partitions
/// the pass built.
fn flow_runs(n: usize, float: bool) -> usize {
    let mut dom = TuiDom::new();
    let root = dom.root();
    let row = dom.create_element("div");
    dom.set_attribute(row, "class", "row").unwrap();
    dom.append_child(root, row).unwrap();
    for _ in 0..n {
        let item = dom.create_element("div");
        dom.append_child(row, item).unwrap();
        for k in 0..2 {
            let p = dom.create_element("p");
            if float && k == 0 {
                dom.set_attribute(p, "class", "f").unwrap();
            }
            let t = dom.create_text_node("x");
            dom.append_child(p, t).unwrap();
            dom.append_child(item, p).unwrap();
        }
    }
    let sheet =
        rdom_css::from_css_strict(".row { display: flex } .f { float: left; width: 1 }").unwrap();
    dom.cascade(&sheet);
    FLOW_RUNS.with(|c| c.set(0));
    dom.layout_dom(Rect::new(0, 0, 40, 10));
    FLOW_RUNS.with(|c| c.get())
}

/// Without a float nothing is partitioned for it (each item's inline
/// sizes were, every measurement); with one, its container is.
#[test]
fn block_inline_sizes_partition_floats_only_when_one_floats() {
    assert_eq!(flow_runs(8, false), 0);
    assert!(flow_runs(8, true) > 0);
}

/// C9G-CLEARANCE-COST — §8.3.1's "the child has no clearance" is decided
/// only where a float may give it one: nested blocks with no float in the
/// document build no box sequence for it.
#[test]
fn clearance_is_not_scanned_without_floats() {
    use crate::render::layout_pass::block::CLEARANCE_SCANS;
    let mut dom = TuiDom::new();
    let root = dom.root();
    let mut parent = root;
    for _ in 0..6 {
        let div = dom.create_element("div");
        dom.append_child(parent, div).unwrap();
        let t = dom.create_text_node("x");
        dom.append_child(div, t).unwrap();
        let inner = dom.create_element("div");
        dom.append_child(div, inner).unwrap();
        parent = inner;
    }
    let sheet = rdom_css::from_css_strict("div { margin-top: 1 }").unwrap();
    dom.cascade(&sheet);
    CLEARANCE_SCANS.with(|c| c.set(0));
    dom.layout_dom(Rect::new(0, 0, 40, 30));
    assert_eq!(CLEARANCE_SCANS.with(|c| c.get()), 0);
}

/// C10G-IDLE-SCANS — the first formatted line (CSS Pseudo-Elements 4
/// §2.2) is looked for only in a document whose sheets style
/// `::first-line` or `::first-letter`: nested blocks of text, none styled,
/// climb no ancestor per packed flow (each flow climbed to the root).
#[test]
fn no_first_line_rule_no_climb() {
    use crate::render::inline::first_line::cost::HOST_CLIMBS;
    let mut dom = TuiDom::new();
    let root = dom.root();
    let mut parent = root;
    for _ in 0..6 {
        let div = dom.create_element("div");
        dom.append_child(parent, div).unwrap();
        let t = dom.create_text_node("x");
        dom.append_child(div, t).unwrap();
        let inner = dom.create_element("div");
        dom.append_child(div, inner).unwrap();
        parent = inner;
    }
    dom.cascade(&rdom_css::from_css_strict("div { color: red }").unwrap());
    HOST_CLIMBS.with(|c| c.set(0));
    dom.layout_dom(Rect::new(0, 0, 40, 30));
    assert_eq!(HOST_CLIMBS.with(|c| c.get()), 0);
}

/// An image's height is asked for up through its containers, each once:
/// nested stretched rows do not double the work at every level.
#[test]
fn a_height_known_from_the_place_is_worked_out_once_a_container() {
    use crate::render::layout_pass::replaced::HEIGHTS_ASKED;
    let asked = |depth: usize| {
        let mut dom = TuiDom::new();
        let mut parent = dom.root();
        for _ in 0..depth {
            let row = dom.create_element("div");
            dom.set_attribute(row, "class", "row").unwrap();
            dom.append_child(parent, row).unwrap();
            parent = row;
        }
        let sheet = rdom_css::from_css_strict(".row { display: flex }").unwrap();
        dom.cascade(&sheet);
        HEIGHTS_ASKED.with(|c| c.set(0));
        crate::render::layout_pass::replaced::declared_height(&dom, Some(parent));
        HEIGHTS_ASKED.with(|c| c.get())
    };
    assert!(asked(12) <= 13, "{}", asked(12));
}
