# STATE

What the next release is made of, and what was released. Nothing else lives here: details of a release are in
[`CHANGELOG.md`](CHANGELOG.md), open debt and accepted risks in [`specs/TECH_DEBT.md`](specs/TECH_DEBT.md), decisions
and the roadmap in [`specs/DESIGN.md`](specs/DESIGN.md).

## Next release

**0.9.0 — location, history and links, as the web platform has them** (`specs/NAVIGATION.md`): a link opens a screen,
Back returns to it as it was, an app starts at any location, and an agent that reads the crate copies this pattern.

- [x] Design, and an adversarial read of it
- [x] rdom-core: `Location`, the `navigate` event's payload, `:target`
- [x] rdom-tui: `navigation()`, `intercept`, links, Alt+arrows, scroll and focus
- [ ] rdom-capture: a session's location, `navigate`
- [ ] `docs/APPS.md`, "Building an app"; `examples/app.rs` and its tests
- [ ] The showcase's sidebar and the acid example's pager moved to it; every other example checked
- [ ] The rule in `CLAUDE.md`, both READMEs, recipes
- [ ] A fresh agent builds an app from the packaged crate alone
- [ ] Milestone reviews, release

## Releases

Newest first.

| Version | Date | Scope |
|---|---|---|
| 0.8.1 (rdom-capture 0.3.1) | 2026-12-24 | Security: a link's `href` cannot send control characters to the terminal; Enter follows a focused link |
| 0.8.0 (core 0.6.3, rdom-capture 0.3.0) | 2026-12-24 | ASYNC: work beside the app with `ctx.spawn`, `AbortSignal` in full, `App::wait_until`, a loop other threads wake at once; the other crates unchanged |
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
