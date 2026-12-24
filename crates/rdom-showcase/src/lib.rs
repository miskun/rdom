//! `rdom-showcase` — the in-tree TUI app that mounts every rdom
//! primitive in one browsable binary.
//!
//! See [`specs/SHOWCASE.md`](../../specs/SHOWCASE.md) in the project
//! root for the design and milestone plan. This crate is a downstream
//! consumer of the substrate (`rdom-core` + `rdom-style` +
//! `rdom-tui`); it adds zero new types to those crates. Anything the
//! showcase needs that the substrate doesn't already provide lands as
//! a substrate addition first.
//!
//! Not published. Lives in-tree so showcase regressions block CI on
//! every `rdom-tui` change.
//!
//! ## Module layout
//!
//! - [`demo`] — the `Demo` trait, `Category` enum, `Source` struct.
//! - [`registry`] — the hardcoded `DEMOS` table.
//! - [`shell`] — `build_shell` constructs the sidebar + main view +
//!   header and returns the `NodeId` consumers mount the active
//!   demo into.
//! - [`nav`] — each demo at its location, `/<slug>`, and the one `navigate`
//!   listener that shows it.
//! - [`mod@assemble`] — the shell wired up: what the binary runs and what a
//!   capture session opens.
//! - [`capture`] — the showcase as an `rdom-capture` app: every demo and
//!   acid page as a fixture; `rdom-showcase-capture` serves it.

pub mod assemble;
pub mod capture;
pub mod demo;
pub mod demos;
pub mod nav;
pub mod registry;
pub mod shell;
pub mod status_bar;

pub use assemble::assemble;
pub use demo::{Category, Demo, Source};
pub use nav::{
    demo_at, demo_href, mount_demo, seed_tree_cursor, wire_mouse_position_indicator, wire_screens,
    wire_scroll_indicator, wire_sidebar_click,
};
pub use registry::DEMOS;
pub use shell::{ShellHandles, build_shell};
pub use status_bar::{seed_default_hints, wire_focus_hints};

/// `UPGRADING-0.6.md`'s Rust snippets, compiled and run as doctests so the
/// upgrade guide keeps compiling as the API moves (C15G-UPGRADING). Hosted
/// here because the guide sits outside every published crate.
#[cfg(doctest)]
#[doc = include_str!("../../../UPGRADING-0.6.md")]
struct UpgradingDoctests;

/// The workspace README's examples, compiled as doctests (C16G-HYGIENE);
/// hosted here for the same reason.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct RootReadmeDoctests;
