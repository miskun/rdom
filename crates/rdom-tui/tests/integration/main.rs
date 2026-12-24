//! Consolidated `rdom-tui` integration tests.
//!
//! All `tests/*.rs` files previously compiled as separate binaries
//! (one per file × ~5MB debug binary × statically-linked crate);
//! consolidating them into a single test target collapses 32 link
//! steps into 1, cutting workspace test build time by ~15s.
//!
//! Pattern: each former `tests/<name>.rs` is now
//! `tests/integration/<name>.rs` declared here as a module. The
//! shared `common` module hosts the headless render helpers and is
//! `pub mod`-exposed so module siblings can `use crate::common::...`.
//! Demo paint snapshots live in `rdom-showcase`'s suite, next to the
//! demos they pin; this crate does not depend on its consumer.
//!
//! Adding a new integration test: drop the file alongside this
//! `main.rs` and add a `mod <filename_without_rs>;` line below.
//!
//! Exception: `tests/inline_flow.rs` is its own target because it
//! uses `VirtualScreen`, which needs the `test-util` feature
//! (`required-features` in `Cargo.toml`; the crate's self
//! dev-dependency enables it for every test build).

#![allow(dead_code)] // Some test helpers are only used by a
// subset of modules; the allow keeps things tidy without forcing
// per-file pragmas.

pub mod common;

mod append_text_reflows_layout;
mod bfc_cascade;
mod border_model_contract;
mod button_flex_repro;
mod calc_layout;
mod client_geometry;
mod css_phase1;
mod css_phase10;
mod css_phase11;
mod css_phase12;
mod css_phase13;
mod css_phase14;
mod css_phase15;
mod css_phase2_gates;
mod css_phase3_colors;
mod css_phase3_gates;
mod css_phase4;
mod css_phase4_gates;
mod css_phase5;
mod css_phase6;
mod css_phase7;
mod css_phase8;
mod css_phase9;
mod css_values;
mod cssom_cascade;
mod event_request_redraw;
mod flex_blockifies_inline_children;
mod flex_shorthand;
mod flex_shrink;
mod flex_two_slot_layout;
mod glyph_overpaint;
mod image;
mod image_placeholders;
mod image_src;
mod image_tiles;
mod implicit_detach_events;
mod input_render_integration;
mod m5_abortsignal;
mod migration_hints;
mod navigation_styles;
mod nested_collapse_content_inset;
mod nested_collapse_root_opacity;
mod nested_scroll_overflow;
mod node_setters_drive_layout;
mod padding_box_paint_clip;
mod percent_units;
mod pixel_canvas;
mod seed_inline_styles;
mod select_render_integration;
mod style_tags;
mod subtree_replacement_contract;
mod tab_form_integration;
mod tasks;
mod textarea_integration;
mod transparent_collapse_propagation;
mod ua_focus_overridable;
