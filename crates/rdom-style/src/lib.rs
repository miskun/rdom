//! # rdom-style — CSS data model + property dispatch for rdom
//!
//! Leaf crate that holds the **value types** consumed by both the
//! CSS string parser (`rdom-css`) and the cascade/layout/paint
//! pipeline (`rdom-tui`):
//!
//! - [`TuiStyle`] — author-input style block; what every cascade
//!   rule writes into.
//! - [`ComputedStyle`] — post-cascade concrete values.
//! - [`Stylesheet`] / [`Rule`] — the rule collection + UA defaults.
//! - [`TuiColor`], [`Color`], [`Modifier`] — color + modifier
//!   primitives.
//! - [`Value`], [`Specificity`], [`ImportantMask`] — cascade
//!   primitives.
//! - [`layout`] — `Display`, `Direction`, `WhiteSpace`, `Size`,
//!   `Padding`, `Border`, `Position`, `Length`, `ZIndex`,
//!   `Overflow`, `LayoutRect`, …
//! - [`transition`] — animation type system.
//! - [`keyframes`] — `@keyframes` rules and the `animation-*` values.
//! - [`property_dispatch`] — the single name→(setter, serializer)
//!   table both `rdom-css` (parser) and `rdom-tui`
//!   (`StyleDeclaration`) consume.
//! - [`parse`] — token-level CSS parsing primitives used by
//!   `property_dispatch` and re-exported for `rdom-css`'s block
//!   parser.
//! - [`backend`] — hooks a style engine's cascade calls (`var()`
//!   substitution and custom-property resolution); not for apps.
//!
//! ## Why a leaf crate
//!
//! Pre-refactor `rdom-css` depended on `rdom-tui` (for `TuiStyle`),
//! which made the parser transitively depend on cascade, layout,
//! paint, runtime, crossterm — violating CLAUDE.md's "parser must
//! not require a runtime or a backend" rule. Step 26's
//! `StyleDeclaration` would have closed a Cargo cycle. Extracting
//! the data model into this leaf inverts the dep direction so:
//!
//! ```text
//! rdom-core    (substrate)
//!     ↑
//! rdom-style   (this crate — data model + property_dispatch)
//!     ↑      ↑
//! rdom-css   rdom-tui
//! ```
//!
//! Authors keep using `rdom_tui::TuiStyle` etc.; `rdom-tui`
//! re-exports our types for backward compatibility.

#![forbid(unsafe_code)]

pub mod animation;
pub mod backend;
pub mod calc;
pub mod conditional;
pub mod counters;
pub mod keyframes;
pub mod layout;
pub mod parse;
pub mod property_dispatch;
pub mod registration;
pub mod transition;
mod var;

mod absolute;
mod attr;
pub mod color;
mod computed;
mod content;
mod custom_value;
mod modifier;
mod pixels;
mod quotes;
mod shared;
mod specificity;
mod stylesheet;
mod tui_color;
mod tui_style;
mod ua;
mod value;

pub use color::Color;
pub use computed::{ComputedStyle, VarMap};
pub use conditional::{supports, supports_condition};
pub use content::{Content, ContentContext, QuoteKind};
pub use counters::{CounterOp, CounterStyle};
pub use custom_value::CustomValue;
pub use keyframes::{
    AnimationComposition, AnimationDirection, AnimationDuration, AnimationFillMode, AnimationName,
    AnimationPlayState, AnimationTimeline, IterationCount, Keyframe, KeyframeSelector,
    KeyframesRule, RangeBoundary, ResolvedKeyframe, TimelineAxis, TimelineInset, TimelineName,
    TimelineRangeName, TimelineScope, TimelineScroller,
};
pub use modifier::Modifier;
pub use quotes::{QuotePair, Quotes, auto_quotes};
pub use registration::{
    Multiplier, PropertyRegistration, PropertySyntax, PropertySyntaxError, RegisterPropertyError,
    SyntaxComponent,
};
pub use shared::Shared;
pub use specificity::Specificity;
pub use stylesheet::{
    ConditionId, ConditionKind, ConditionRule, EditError, Import, Layer, LayerId, LayerOrder,
    PositionTryRule, PseudoElementTarget, Rule, RuleContext, RuleIndex, RuleOrigin, Scope, ScopeId,
    SourceFile, SourceLocation, StyleError, StyleSelector, Stylesheet, UserActionState,
    pseudo_element_names,
};
pub use transition::{
    LinearStop, TimingFunction, TransitionBehavior, TransitionProperty, TransitionRule,
};
pub use tui_color::{ColorContext, ColorFunction, TuiColor, parse_color, resolve_tui_color};
pub use tui_style::{
    AnchorDeclarations, CustomDeclaration, EffectsDeclarations, FontDeclarations,
    FragmentationDeclarations, GridDeclarations, ImageDeclarations, ImportantMask,
    MaskDeclarations, MotionDeclarations, MulticolDeclarations, TableDeclarations,
    TextDeclarations, TextDecorationDeclarations, TuiStyle, UiDeclarations,
};
pub use value::Value;
pub use var::PendingDeclaration;

/// The README's examples, compiled and run as doctests so they keep
/// compiling as the API moves.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

// The style data is `Send + Sync` — a sheet or a declaration block can be
// parsed on one thread and used on another (`Shared` is an `Arc`, a
// `CustomValue` and a `TuiColor` count atomically). Asserted at compile
// time, so a non-`Send` field fails here rather than in a consumer's
// `spawn` (C16G-HARDENING).
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TuiStyle>();
    assert_send_sync::<Stylesheet>();
    assert_send_sync::<CustomValue>();
    assert_send_sync::<TuiColor>();
    assert_send_sync::<color::ColorDepth>();
};
