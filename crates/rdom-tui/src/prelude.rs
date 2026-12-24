//! One-stop import for the common API. `use rdom_tui::prelude::*;`
//! brings in the types a typical app needs: `TuiDom`, the node
//! accessor traits, the style types a stylesheet is built from (the
//! builders' arguments: sizes, colors, borders, `box-sizing`, text
//! alignment, line height, decorations, font weight, containment,
//! columns, anchor positioning, transforms, filters, blending,
//! clipping, …), and
//! extension traits whose methods (`cascade`, `set_width`, `computed`,
//! ...) would otherwise be invisible until imported.
//!
//! It is not the full surface: a value type a typical app never names
//! (`PaintLength`, `CornerStyle`, `ColorFunction`, …), a migration
//! hint's type, and rdom-style's modules (`style::parse`,
//! `style::property_dispatch`, `style::backend`) are at the crate root
//! — `use rdom_tui::*;` reaches every one of them.
//!
//! ## M4 accessor surface
//!
//! The prelude re-exports the M4b accessor traits so a single
//! `use rdom_tui::prelude::*;` brings them in scope:
//!
//! - [`TuiAccessors`] — per-element read
//!   methods (`value`, `checked`, `style`, per-tag accessors).
//! - [`TuiAccessorsMut`] — per-element
//!   write methods (`set_value`, `style_mut`, `focus`, `click`,
//!   …).
//! - [`TuiDocAccessors`] — document-level
//!   read methods (`element_from_point`,
//!   `caret_position_from_point`).
//!
//! ### Smart vs narrow accessors
//!
//! Every form-control reading method ships in two shapes:
//!
//! - **Smart** (e.g. [`value()`](crate::TuiAccessors::value)) —
//!   dispatches on tag at runtime. `dom.node(id).value()` works
//!   whether `id` is an `<input>`, `<textarea>`, or `<select>`;
//!   returns `None` on any other tag.
//! - **Narrow** (e.g.
//!   [`input_value()`](crate::TuiAccessors::input_value),
//!   [`select_value()`](crate::TuiAccessors::select_value),
//!   [`option_value()`](crate::TuiAccessors::option_value), and
//!   the rest of the per-tag set) —
//!   returns `None` for any tag *other than the named one*.
//!
//! Reach for the narrow variant when you already know the tag
//! (or want a compile-time-readable assertion at the call site
//! that "this should be an input"); reach for the smart variant
//! at generic walk-the-tree code where the tag is dynamic.
//!
//! ## `NodeMutHtml` (not in the prelude)
//!
//! The `set_inner_html` / `set_outer_html` / `insert_adjacent_html`
//! extension trait lives in `rdom-parser` and is intentionally
//! NOT re-exported here — `rdom-tui` doesn't depend on
//! `rdom-parser`. Apps that need it write
//! `use rdom_parser::NodeMutHtml;` alongside the prelude
//! import.
//!
//! For the full surface use `rdom_tui::*` directly (every CHANGELOG
//! migration hint compiles against it, `tests/integration/migration_hints.rs`);
//! for access to `rdom-core` internals use `rdom_tui::core_api::…`.

/// Test-only VT emulator (`test-util` feature).
#[cfg(any(test, feature = "test-util"))]
pub use crate::VirtualScreen;
pub use crate::{
    // Ending listeners and work (`AbortSignal::until_aborted`)
    AbortController,
    AbortError,
    AbortSignal,
    // Selected rdom-core re-exports most apps will need
    AdjacentPosition,
    // Ext + layout
    Align,
    Alignment,
    // Containment, multi-column, anchor positioning, transforms, filters,
    // compositing and clipping (the builders' arguments)
    AnchorName,
    // Runtime primitives
    App,
    AppContext,
    AppHandle,
    AreaKeyword,
    Backend,
    BasicShape,
    BlendMode,
    // Style values (the builders' arguments)
    Border,
    BorderRadius,
    BorderStyle,
    BoxShadow,
    BoxSizing,
    BreakBetween,
    BreakInside,
    // Render primitives (paint layer)
    Buffer,
    // Style types (cascade layer)
    CascadeExt,
    Cell,
    CellDiff,
    ClipPath,
    ClipRect,
    Color,
    ColorScheme,
    ColumnCount,
    ColumnSpan,
    ColumnWidth,
    CompletedFrame,
    ComputedStyle,
    Contain,
    ContainerSize,
    ContainerType,
    Content,
    ControlFlow,
    CounterStyle,
    CrosstermBackend,
    Direction,
    DirtyTracker,
    Display,
    DomError,
    // What a spawned task reaches the DOM through
    DomHandle,
    Event,
    EventPhase,
    FilterFunction,
    FilterList,
    FlexDirection,
    FlexWrap,
    Flow,
    FocusOptions,
    FontStyle,
    FontWeight,
    GapValue,
    GridAutoFlow,
    GridLine,
    GridTemplate,
    GridTemplateAreas,
    // The Custom Highlight API (`dom.highlights_mut().set(name, Highlight::new(ranges))`)
    Highlight,
    HitTestExt,
    ImportantMask,
    InteractionKind,
    IntrinsicSize,
    Isolation,
    LayoutExt,
    LayoutRect,
    Length,
    LineHeight,
    // List styles (`list_style_type(ListStyleType::Style(CounterStyle::named(…)))`)
    ListStylePosition,
    ListStyleType,
    ListenerOptions,
    // Where the app is, its history, and one listener that shows the screens
    // (`ctx.intercept`)
    Location,
    Margin,
    MaxSize,
    MinSize,
    Modifier,
    Mutation,
    MutationObserver,
    NavigateOptions,
    Navigation,
    NavigationEntry,
    NavigationError,
    NavigationKey,
    NavigationType,
    NodeData,
    NodeId,
    NodeType,
    ObserverId,
    Overflow,
    Padding,
    PaintExt,
    PixelContext,
    // Selection types (re-exported from rdom-core)
    Position,
    PositionAnchor,
    PositionArea,
    PseudoElementTarget,
    Range,
    Rect,
    RenderContext,
    RepeatCount,
    RouteOutcome,
    Router,
    Rule,
    RuleOrigin,
    Selection,
    Size,
    Specificity,
    Style,
    StyleError,
    Stylesheet,
    Terminal,
    TerminalGuard,
    TestBackend,
    TextAlign,
    TextCase,
    TextDecoration,
    TextDecorationLine,
    TextDecorationStyle,
    TextDirection,
    TextTransform,
    TimerCtx,
    TrackBreadth,
    TrackList,
    TrackSize,
    TransformFunction,
    TransformList,
    Translate,
    TryFallback,
    TryTactic,
    // Author-facing accessor traits (M4b)
    TuiAccessors,
    TuiAccessorsMut,
    TuiColor,
    // TUI event wrapper + dispatch extension
    TuiDispatchExt,
    TuiDocAccessors,
    // Core aliases
    TuiDom,
    TuiEvent,
    TuiEventCtx,
    TuiExt,
    TuiNavigate,
    // Extension traits (methods invisible without them)
    TuiNodeExt,
    TuiNodeMut,
    TuiNodeMutExt,
    TuiNodeRef,
    TuiStyle,
    // `spawn`, `request_animation_frame` and the other timers on an event context
    TuiTimers,
    UserSelect,
    Value,
    VarMap,
    VerticalAlign,
    Viewport,
    Visibility,
    WhiteSpace,
    encode_uri_component,
};
