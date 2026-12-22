//! Terminal rendering primitives — `Color`, `Modifier`, `Style`, `Rect`.
//!
//! These are the low-level types the paint pipeline deals in. Distinct
//! from the cascade types (`TuiColor`, `TuiStyle`, `ComputedStyle`)
//! which represent the style system's *inputs* and *computed results*.
//!
//! ## Module layout
//!
//! - [`Color`] — `Color` enum (Reset, ANSI-16 named, Indexed, Rgb),
//!   re-exported from `rdom_style`
//! - [`Modifier`] — `Modifier` bitflags (9 SGR effects), re-exported
//!   from `rdom_style`
//! - [`style`] — `Style` with `add_modifier`/`sub_modifier` + `patch()`
//! - [`rect`] — `Rect` (unsigned grid rectangle with saturating math)
//!
//! Phase 13 adds `Cell` + `Buffer` on top of these; Phase 14 adds
//! `Backend` and `Terminal` for actual ANSI emission.

pub mod backend;
pub mod backend_crossterm;
pub(crate) mod box_tree;
pub mod buffer;
pub mod cell;
pub(crate) mod clip;
pub(crate) mod compose;
pub(crate) mod graphics;
pub(crate) mod highlight_index;
pub mod inline;
pub mod layout_pass;
pub mod paint_pass;
pub(crate) mod pixels;
pub mod rect;
pub(crate) mod resizer;
pub mod sgr;
mod sgr_capabilities;
pub(crate) mod stacking;
pub mod style;
pub mod terminal;
#[cfg(any(test, feature = "test-util"))]
pub mod virtual_screen;
pub(crate) mod visibility;

pub use backend::{Backend, TestBackend};
pub use backend_crossterm::{CrosstermBackend, enter_tui_mode, leave_tui_mode};
pub use box_tree::MAX_LAYOUT_DEPTH;
pub use buffer::Buffer;
pub use cell::{Cell, CellDiff};
// `Color` + `Modifier` live in rdom-style as of the M4b mid-stream
// restructure; re-exported here so existing `rdom_tui::render::Color`
// callers keep working.
pub use graphics::{ImageCell, ImageSupport};
pub use inline::{
    GeneratedFragment, InlineFlow, InlineFragment, InlineLayout, LineBox, compute_inline_layout,
    compute_inline_layout_for_run, inline_flow_for_text, inline_flow_layout,
};
pub use layout_pass::LayoutExt;
pub use paint_pass::PaintExt;
pub use rdom_style::{Color, Modifier};
pub use rect::Rect;
pub use sgr::{
    SgrCapabilities, SgrState, emit_cup, emit_reset, emit_sgr_transition, emit_sgr_transition_at,
    emit_sgr_transition_for,
};
pub use style::Style;
pub use terminal::{CompletedFrame, Terminal, TerminalGuard};
#[cfg(any(test, feature = "test-util"))]
pub use virtual_screen::VirtualScreen;
