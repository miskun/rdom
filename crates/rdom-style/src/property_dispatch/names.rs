//! The property names the dispatch table recognizes: the canonical
//! list ([`property_names`], the flow-relative names of `logical`
//! appended), the ASCII case folding every entry point applies
//! ([`canonical_property_name`]), and the names the `all` shorthand
//! covers ([`all_property_names`]). Which fields each name owns is
//! `table`.

/// Every CSS property name the dispatch table recognizes, in the
/// canonical order step 27's camelCase aliases iterate.
const PROPERTY_NAMES: &[&str] = &[
    // Color / text
    "color",
    "background-color",
    "background",
    "background-image",
    "background-position",
    "background-size",
    "background-repeat",
    "background-attachment",
    "background-origin",
    "background-clip",
    "font-weight",
    "font-style",
    "font",
    "font-size",
    "font-family",
    "font-stretch",
    "font-width",
    "font-variant",
    "text-decoration",
    "text-decoration-line",
    "text-decoration-style",
    "text-decoration-color",
    "text-decoration-thickness",
    "text-underline-offset",
    "text-underline-position",
    "text-decoration-skip-ink",
    "opacity",
    // Layout — keywords
    "display",
    "flex-direction",
    "flex-wrap",
    "flex-flow",
    "justify-content",
    "align-content",
    "align-items",
    "align-self",
    "justify-items",
    "justify-self",
    "place-content",
    "place-items",
    "place-self",
    "white-space",
    "user-select",
    "pointer-events",
    "visibility",
    "caret-color",
    "caret-text-color",
    "caret-shape",
    "caret-animation",
    "caret",
    "accent-color",
    "appearance",
    "-webkit-appearance",
    "field-sizing",
    "resize",
    // Layout — overflow
    "overflow",
    "overflow-x",
    "overflow-y",
    "overflow-clip-margin",
    "text-overflow",
    "line-clamp",
    "max-lines",
    "block-ellipsis",
    "continue",
    "-webkit-line-clamp",
    "-webkit-box-orient",
    "scrollbar-gutter",
    "scrollbar-width",
    "scrollbar-color",
    "outline",
    "outline-style",
    "outline-width",
    "outline-color",
    "outline-offset",
    "cursor",
    "overscroll-behavior",
    "overscroll-behavior-x",
    "overscroll-behavior-y",
    "scroll-padding",
    "scroll-padding-top",
    "scroll-padding-right",
    "scroll-padding-bottom",
    "scroll-padding-left",
    "scroll-margin",
    "scroll-margin-top",
    "scroll-margin-right",
    "scroll-margin-bottom",
    "scroll-margin-left",
    "scroll-snap-type",
    "scroll-snap-align",
    "scroll-snap-stop",
    "scroll-behavior",
    // Layout — sizing
    "width",
    "height",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "aspect-ratio",
    "box-sizing",
    "interpolate-size",
    "contain-intrinsic-size",
    "contain",
    "content-visibility",
    "will-change",
    // CSS Transforms 1 / 2
    "translate",
    "rotate",
    "scale",
    "transform",
    "transform-origin",
    "transform-box",
    // Filter Effects 1 / 2
    "filter",
    "backdrop-filter",
    // Compositing and Blending 1
    "mix-blend-mode",
    "isolation",
    "background-blend-mode",
    // CSS Images 3
    "object-fit",
    "object-position",
    // CSS Masking 1
    "clip-path",
    "clip",
    "mask",
    "mask-image",
    "mask-mode",
    "mask-repeat",
    "mask-position",
    "mask-clip",
    "mask-origin",
    "mask-size",
    "mask-composite",
    "mask-type",
    "mask-border",
    "mask-border-source",
    "mask-border-slice",
    "mask-border-width",
    "mask-border-outset",
    "mask-border-repeat",
    "mask-border-mode",
    "container",
    "container-name",
    "container-type",
    "contain-intrinsic-width",
    "contain-intrinsic-height",
    "contain-intrinsic-inline-size",
    "contain-intrinsic-block-size",
    "gap",
    "row-gap",
    "column-gap",
    // CSS Multi-column 1
    "columns",
    "column-count",
    "column-width",
    "column-rule",
    "column-rule-style",
    "column-rule-width",
    "column-rule-color",
    "column-span",
    "column-fill",
    // CSS Fragmentation 3
    "break-before",
    "break-after",
    "break-inside",
    "page-break-before",
    "page-break-after",
    "page-break-inside",
    "orphans",
    "widows",
    "box-decoration-break",
    // Flex shorthand (sets width and height in one declaration).
    "flex",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "order",
    // Grid (CSS Grid 2)
    "grid",
    "grid-template",
    "grid-template-columns",
    "grid-template-rows",
    "grid-template-areas",
    "grid-auto-columns",
    "grid-auto-rows",
    "grid-auto-flow",
    "grid-row-start",
    "grid-row-end",
    "grid-column-start",
    "grid-column-end",
    "grid-row",
    "grid-column",
    "grid-area",
    // Padding (shorthand + longhands)
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    // Margin (shorthand + longhands)
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "margin-trim",
    // Box decoration
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-style",
    "border-top-style",
    "border-right-style",
    "border-bottom-style",
    "border-left-style",
    "border-color",
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
    "border-width",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-right-radius",
    "border-bottom-left-radius",
    "box-shadow",
    "border-collapse",
    "border-spacing",
    "table-layout",
    "caption-side",
    "empty-cells",
    "content",
    "quotes",
    // Lists (CSS Lists 3)
    "list-style",
    "list-style-type",
    "list-style-position",
    "list-style-image",
    "marker-side",
    // Positioning (M2)
    "position",
    "top",
    "right",
    "bottom",
    "left",
    "z-index",
    "overlay",
    "float",
    "clear",
    "inset",
    // CSS Anchor Positioning 1
    "anchor-name",
    "anchor-scope",
    "position-anchor",
    "position-area",
    "position-try",
    "position-try-fallbacks",
    "position-try-order",
    "position-visibility",
    // Transitions (M3)
    "transition-property",
    "transition-duration",
    "transition-timing-function",
    "transition-delay",
    "transition-behavior",
    "transition",
    // Animations (CSS Animations 1 / 2)
    "animation-name",
    "animation-duration",
    "animation-timing-function",
    "animation-delay",
    "animation-iteration-count",
    "animation-direction",
    "animation-fill-mode",
    "animation-play-state",
    "animation-composition",
    "animation-timeline",
    "animation",
    // Scroll-driven animations (Scroll-driven Animations 1)
    "scroll-timeline-name",
    "scroll-timeline-axis",
    "view-timeline-name",
    "view-timeline-axis",
    "view-timeline-inset",
    "scroll-timeline",
    "view-timeline",
    "timeline-scope",
    "animation-range-start",
    "animation-range-end",
    "animation-range",
    // Counters (CSS Lists 3)
    "counter-reset",
    "counter-increment",
    "counter-set",
    // Color adjustment (CSS Color Adjust 1)
    "color-scheme",
    // Text (CSS Text 3 / 4)
    "white-space-collapse",
    "text-wrap-mode",
    "word-break",
    "overflow-wrap",
    "word-wrap",
    "line-break",
    "hyphens",
    "tab-size",
    "text-transform",
    "text-indent",
    "text-align",
    "text-align-all",
    "text-align-last",
    "text-justify",
    "text-wrap",
    "text-wrap-style",
    "letter-spacing",
    "word-spacing",
    // Inline layout (CSS Inline 3)
    "line-height",
    "vertical-align",
    // Writing modes (CSS Writing Modes 4)
    "direction",
    "writing-mode",
];

/// `name` as the table spells it. CSS property names are ASCII
/// case-insensitive (CSS Syntax 3 §5.4.4 matches a declaration's name
/// case-insensitively; CSSOM `setProperty` lowercases it), except
/// custom properties (`--*`), whose names are case-sensitive (CSS
/// Variables 1 §2). Borrows unless there is an uppercase letter to
/// fold. Every public dispatch entry point folds through this, so the
/// block parser and CSSOM agree.
pub fn canonical_property_name(name: &str) -> std::borrow::Cow<'_, str> {
    if name.starts_with("--") || !name.bytes().any(|b| b.is_ascii_uppercase()) {
        std::borrow::Cow::Borrowed(name)
    } else {
        std::borrow::Cow::Owned(name.to_ascii_lowercase())
    }
}

/// The properties the `all` shorthand leaves alone besides custom
/// properties (CSS Cascade 4 §3.2). Neither is in the table yet; listed
/// so they stay excluded when they land.
const ALL_EXCLUDES: &[&str] = &["direction", "unicode-bidi"];

/// The property names `all` sets: the whole table minus
/// [`ALL_EXCLUDES`], so a property added to the table is covered
/// without touching `all`.
pub(super) fn all_property_names() -> impl Iterator<Item = &'static str> {
    property_names()
        .iter()
        .copied()
        .filter(|n| !ALL_EXCLUDES.contains(n))
}

/// The full list of property names supported by the dispatch
/// table. Sorted by category, not alphabetic — step 27's iteration
/// preserves this order for stable camelCase output. The flow-relative
/// properties (CSS Logical 1, `logical.rs`) come last.
pub fn property_names() -> &'static [&'static str] {
    static NAMES: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        PROPERTY_NAMES
            .iter()
            .chain(super::logical::NAMES)
            .copied()
            .collect()
    })
}
