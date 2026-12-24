//! The acid test, full screen, a page at a time (`specs/ACID.md`).
//!
//! Run: `cargo run -p rdom-showcase --example acid -- <page>` (page 1 by
//! default). Page 3 is at the location `/3`. Ctrl+N / Ctrl+P go to the next
//! and the previous page, Alt+Left to the one before in the history —
//! pages 1–9 and 13 the static tiles, 10–12 the stage-2 tiles, live: hover,
//! click, type and scroll them as the interactive steps do — and Ctrl+C
//! quits. The references are derived for a 120 × 50 page; the footer
//! below it (page number and keys) takes one more row, so run it in a
//! 120 × 51 terminal or larger — the footer says when it is too small.
//!
//! Implementation lives in `rdom_showcase::demos::acid` — every page is
//! browsable, stacked, in the showcase under "Built-ins → Acid".

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let page = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1);
    rdom_showcase::demos::acid::run_standalone(page)
}
