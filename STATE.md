# STATE

What the next release is made of, and what was released. Nothing else lives here: details of a release are in
[`CHANGELOG.md`](CHANGELOG.md), open debt and accepted risks in [`specs/TECH_DEBT.md`](specs/TECH_DEBT.md), decisions
and the roadmap in [`specs/DESIGN.md`](specs/DESIGN.md).

## Next release: 0.8.0, work beside the app

**Scope** ([`specs/ASYNC.md`](specs/ASYNC.md)): a listener starts something slow, the app stays alive, and the result
reaches the DOM. rdom-tui 0.8.0, rdom-core 0.6.3, rdom-capture 0.3.0; the other crates are unchanged.

- [x] The rest of `AbortSignal` in rdom-core
- [x] The loop wakes at once for another thread (Unix; Windows: `ASYNC-WAKE-1`)
- [x] `ctx.spawn` and `DomHandle`; timers and stylesheets from every context; `App::wait_until`
- [x] `settle` and `pending_tasks` in rdom-capture
- [x] The recipes' "Background work", the `background_work` example, the showcase's search demo; tests and demos use it
- [x] A fresh agent with only the packaged crate writes a cancelled search with it
- [ ] Independent review, its findings fixed; the two milestone reviews
- [ ] Mutation proofs, speed and end-to-end checks in a real terminal
- [ ] Publish, tag, smoke test from crates.io

## Releases

Newest first.

| Version | Date | Scope |
|---|---|---|
| 0.7.1 (core 0.6.2, parser 0.6.1, rdom-capture 0.2.1) | 2026-12-23 | IMAGES: sharp at any size, handed over in files, made on threads, less memory; the rough edges of 0.7.0 |
| 0.7.0 (style / css / tui; rdom-capture 0.2.0) | 2026-12-22 | IMAGES: `<img>` and pixel `<canvas>`; rdom-core 0.6.1 and rdom-parser 0.6.0 unchanged. Breaking: `ComputedStyle` / `TuiStyle` gained `image` |
| rdom-capture 0.1.1 | 2026-11-24 | Images draw the 17 TUI symbols unscii lacks (`✗ › ‹ ∙ ⏎ …`, #1); only rdom-capture bumps |
| rdom-capture 0.1.0 (+ core/style/css 0.6.1, tui 0.6.6) | 2026-11-07 | CAPTURE: headless capture sessions, inspector, edits, images, variants, audits, motion, record/replay |
| 0.6.1 – 0.6.5 | 2026-10-29 → 11-05 | `rdom-tui`-only patch line: the layout flush, the client box, borders follow paint order, out-of-flow children leave the collapse group, flex shrink overflow |
| 0.6.0 | 2026-10-18 | CSS-COMPLETE-2026-10: every CSS feature meaningful in a terminal; acid test |
| 0.5.0 | 2026-09-29 | STABILIZE-2026-09: empty TECH_DEBT open list, "stable and complete"; form validation, `:focus-visible`, live `<style>`. Breaking notes in CHANGELOG "0.5.0" |
| 0.4.0 | 2026-09-24 | HARDENING-2026-09: generational `NodeId`, spec-correct dispatch and document position, whole-literal CSS numbers, at-rule recovery, CSS-wide keywords, `pointer-events`, scrollable text leaves, flex §9.7, and the rest of the program. Breaking notes in CHANGELOG "0.4.0" |
| 0.3.5 – 0.3.14 | 2026-06-03 → 06-06 | `rdom-tui`-only patch line driven by `rdom-virtualtable`: table column sizing, stale-layout fixes, half-block borders, drag-autoscroll and its robustness follow-ups. Latest published: **`rdom-tui` 0.3.14**, tag `rdom-tui-v0.3.14` |
| 0.3.0 – 0.3.4 | 2026-06-02/03 | Substrate honesty for `rdom-extensions`; focus / `:where()` / `drop_subtree` fixes (`rdom-core` 0.3.4 → 0.3.5 at 0.3.11) |
| 0.2.0 | 2026-06-02 | All five crates: showcase, event surface bundle, `calc()`, BFC, native ARIA tree, layered border model |
| 0.1.0 | 2026-05-19 | Initial release: DOM substrate, cascade, flexbox, runtime, builtins, UA sheet, CSS + HTML parsers; editing parity 2026-05-20 |
