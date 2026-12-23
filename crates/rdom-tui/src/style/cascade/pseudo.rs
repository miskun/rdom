//! Pseudo-element styles (`::before`, `::after`, `::backdrop`,
//! `::selection`, `::placeholder`, the scrollbar parts): the same
//! ladder as an element, inheriting from the host's computed style.

use rdom_core::{Dom, NodeId};

use super::content::{declared_content, resolve_onto};
use super::decoration::finalize_used_border;
use super::finalize::finalize_bfc_formation;
use super::inherit::inherit_inheritable_from;
use super::ladder::{Declarations, apply_cascade_ladder, prepare};
use super::matching::{Rules, Scratch};
use super::walk::ElementCx;
use crate::ext::TuiExt;
use crate::style::{ComputedStyle, Content, PseudoElementTarget};

/// The rule targets that style `id`'s `::before` box. An `<input>` /
/// `<textarea>` showing its placeholder paints the placeholder text as
/// its `::before` (UA `:placeholder-shown::before { content:
/// attr(placeholder) }`), so that box *is* the `::placeholder`
/// pseudo-element (CSS Pseudo-Elements 4 §4.3) and its rules layer on
/// top — a `::placeholder` rule wins a specificity tie with a
/// `::before` one. The rules were cut to the `::first-line` property
/// subset when they were built, so they can restyle the text but not
/// replace or move it.
pub(super) fn before_targets(dom: &Dom<TuiExt>, id: NodeId) -> &'static [PseudoElementTarget] {
    const BEFORE: &[PseudoElementTarget] = &[PseudoElementTarget::Before];
    const PLACEHOLDER: &[PseudoElementTarget] = &[
        PseudoElementTarget::Before,
        PseudoElementTarget::Placeholder,
    ];
    let node = dom.node(id);
    let control = matches!(node.tag_name(), Some("input" | "textarea"));
    if control && dom.is_placeholder_shown(id) {
        PLACEHOLDER
    } else {
        BEFORE
    }
}

/// A pseudo-element's computed style over `targets`: rules for any of
/// them apply, and at equal specificity a rule for a later target wins
/// (the axis-specific `::scrollbar-thumb:vertical` layers over the
/// axis-neutral `::scrollbar-thumb`). Content fallback and the
/// `Some`-ness rule are those of the first target. `None` if the
/// pseudo-element should not render (no matching rules AND no legacy
/// `before_content` / `after_content` text set AND no `content`
/// resolved).
pub(super) fn compute_pseudo_style(
    cx: &mut ElementCx<'_, '_>,
    host_computed: &ComputedStyle,
    targets: &[PseudoElementTarget],
    rules: Rules<'_>,
) -> Option<ComputedStyle> {
    let target = &targets[0];
    if *target == PseudoElementTarget::None {
        return None;
    }
    let (dom, id) = (cx.dom, cx.id);
    // A replaced element has no `::before` / `::after` (CSS Pseudo 4 §4.1:
    // its content is outside CSS) — an `<img>`'s `alt` text goes with them. It
    // can be selected, and lie over its `::backdrop` in the top layer.
    let boxless = matches!(
        target,
        PseudoElementTarget::Selection | PseudoElementTarget::Backdrop
    );
    if !boxless && crate::runtime::builtins::image::shown(dom, id).is_some() {
        return None;
    }

    // Collect matching rules for this pseudo across all sheets, with
    // sheet_idx as the secondary tiebreaker.
    cx.scratch.gather(dom, cx.sheets, id, targets, rules);
    // CSS UI 4 §7.1: a control drawn with `appearance: none` does not take
    // its chrome — the UA's `::before` / `::after` rules for it.
    if matches!(
        target,
        PseudoElementTarget::Before | PseudoElementTarget::After
    ) && host_computed.ui.appearance.is_none()
        && crate::style::accent::draws_pseudo_chrome(dom, id)
    {
        cx.scratch.drop_user_agent();
    }
    let fallback = legacy_content(dom, id, target);
    // A keyframe style's keyframe, in the animation origin.
    if !cx.sheets.animation().is_empty() {
        cx.scratch.plan.add_animation();
    }
    // A list item's marker exists without a rule: `list-style-type`
    // makes its content (CSS Lists 3 §3.2).
    let marker = matches!(
        target,
        PseudoElementTarget::Marker
            | PseudoElementTarget::BeforeMarker
            | PseudoElementTarget::AfterMarker
    );
    // A first letter exists whether styled or not (CSS Pseudo 4 §2.3);
    // rdom makes its box where a rule's selector names it — one whose
    // trailing pseudo-classes do not hold yet included, so the letter
    // can be hovered (`::first-letter:hover`, Selectors 4 §3.6.3).
    let letter = *target == PseudoElementTarget::FirstLetter && cx.scratch.gated;
    // No rule styles it and it has no legacy content: there is no box,
    // and nothing to cascade.
    if cx.scratch.sorted.is_empty() && fallback.is_none() && !marker && !letter {
        return None;
    }
    let Scratch {
        sorted,
        ranks,
        plan,
        ..
    } = &*cx.scratch;
    let counters = &mut *cx.counters;

    // Pseudo-elements inherit from the host's computed style (per spec),
    // not from the host's parent.
    // Pseudo-elements don't have their own inline_style on `TuiExt`.
    let decls = Declarations::new(sorted, ranks, None).with_animation(cx.sheets.animation());
    // `attr()` on a pseudo-element reads its originating element's
    // attributes (CSS Values 5 §8.7).
    let attrs = |name: &str| dom.node(id).get_attribute(name);
    let preferred = cx.sheets.color_scheme();
    // The inline-axis flow-relative properties map by the pseudo-element's
    // own `direction`, as for an element (`element::compute_element_style`).
    let directional = decls.has_directional();
    let mut direction = host_computed.text_direction;
    let mut runs = 0;
    let (mut working, substituted, colors) = loop {
        // Pseudo-elements inherit from the host's computed style (per
        // spec), not from the host's parent, and share the host's vars
        // (which came from the merged stylesheet roots).
        let mut working = ComputedStyle::initial();
        // `display` is `inline` until declared (CSS Display 3 §2: its
        // initial value); rdom's elements start from `block` and take
        // their `display` from the UA sheet, which styles no
        // pseudo-element's (C8G-PSEUDO-BOXES).
        working.display = crate::layout::Display::Inline;
        inherit_inheritable_from(&mut working, host_computed);
        working.vars = host_computed.vars.clone();
        working.text_direction = direction;
        let substituted = prepare(
            &mut working,
            plan,
            decls,
            cx.sheets.active_registry(),
            None,
            &attrs,
            cx.sheets.viewport_use(),
        );
        let colors = apply_cascade_ladder(
            &mut working,
            plan,
            decls.with(substituted.as_ref(), direction),
            host_computed,
            preferred,
        );
        if !directional || working.text_direction == direction {
            break (working, substituted, colors);
        }
        // A flow-relative property cannot change `direction`, so the run
        // with the element's own direction settles it: two runs at most.
        runs += 1;
        debug_assert!(runs < 2, "the direction re-run settles `direction`");
        direction = working.text_direction;
    };
    let decls = decls.with(substituted.as_ref(), working.text_direction);
    colors.finalize(&mut working, host_computed.fg, preferred);
    if *target == PseudoElementTarget::Selection {
        super::paired::unpair(&mut working, plan, decls, host_computed);
    }

    // `::before` / `::after` are child boxes of the host (CSS
    // Pseudo-Elements 4 §4): flex items, blockified, when it is a flex
    // container (CSS Flexbox §4).
    if matches!(
        target,
        PseudoElementTarget::Before | PseudoElementTarget::After
    ) && super::blockify::children_are_items(dom, Some(id), host_computed)
    {
        super::blockify::blockify(&mut working);
    }
    super::font::finalize_font(&mut working, host_computed);
    super::quotes::finalize_quotes(&mut working, host_computed, dom, Some(id));
    super::text_decoration::finalize_applied_decorations(
        &mut working,
        host_computed.applied_decorations,
    );
    super::finalize::finalize_justify_items(&mut working, host_computed);
    super::text::finalize_text_align(&mut working, host_computed, false);
    // CSS Overflow 3 §3.1's computed value, which the BFC rule reads.
    working.normalize_overflow();
    super::line_clamp::finalize_line_clamp(&mut working);
    finalize_bfc_formation(&mut working);
    super::anchor::finalize_anchor(&mut working, cx.sheets);
    let root_rows = Some(super::text::root_line_height(dom));
    let (units, line_reads) = super::text::finalize_line_height(
        &mut working,
        host_computed,
        root_rows,
        cx.sheets.viewport(),
    );
    // A pseudo-element's query containers start at its originating
    // element (CSS Conditional 5 §6.4).
    let containers = super::container::unit_containers(dom, id, true);
    let units = super::container::with_unit_sizes(dom, units, containers);
    let reads = line_reads | working.resolve_context_units(&units);
    super::container::note_unit_reads(dom, reads, containers);
    super::media::note_reads(dom, cx.sheets, reads);
    finalize_used_border(&mut working);

    // Resolve content:
    //   - no `content:` declaration at all → the legacy fallback text
    //   - `content: none;` declared → suppress (NO fallback)
    //   - a `<content-list>` → its text, alt text and quote items
    // (An `attr()` read the HOST element's attribute when `prepare`
    // substituted it: `optgroup::before { content: attr(label) }`.)
    // The pseudo-element's own counter ops (the `h2::before {
    // counter-increment: sec }` idiom) — `::before` and `::after` only,
    // the pseudo-elements that are boxes of the tree (CSS Lists 3 §4).
    // It is a child of the host, so its instances are scoped to the
    // host's subtree.
    // `content: none` / `normal` — declared, or no declaration and no
    // legacy text — on `::before` / `::after` generates no box (CSS
    // Pseudo-Elements 4 §2, CSS Generated Content 3 §2): no style, no
    // counter ops (CSS Lists 3 §4.5) and nothing for a transition to run
    // on (C12G-PSEUDO-GONE).
    let declared = declared_content(plan, decls);
    if matches!(
        target,
        PseudoElementTarget::Before | PseudoElementTarget::After
    ) && match &declared {
        None => fallback.is_none(),
        Some(c) => matches!(c, Content::None | Content::Normal),
    } {
        return None;
    }
    let slot = match target {
        PseudoElementTarget::Before => Some(super::counters::OpBox::Before),
        PseudoElementTarget::After => Some(super::counters::OpBox::After),
        _ => None,
    };
    if let Some(slot) = slot {
        let owner = super::counters::Owner { element: id, slot };
        super::counters::reversed::resolve(dom, owner, &mut working);
        counters.enter(Some(id), owner, &working);
    }
    if marker {
        // The UA's `::marker { text-transform: none }` (CSS Lists 3 §3.2's
        // UA sheet), which no author rule reaches: `text-transform` is
        // not among the properties that apply to `::marker`.
        working.text.text_transform = crate::layout::TextTransform::NONE;
    }
    match declared {
        // `content: normal` on `::marker`: the marker `list-style-type`
        // makes — the `list-item` counter in a counter style, between its
        // prefix and suffix, or a string (CSS Lists 3 §3.2, §3.4).
        None | Some(Content::Normal) if marker => {
            let styles = cx.sheets.counter_styles();
            working.content = marker_text(&working, counters, styles);
        }
        Some(declared) => {
            // `quotes: auto` takes the host's content language (§2.1).
            let lang = declared
                .uses_quotes()
                .then(|| super::quotes::content_language(dom, id))
                .flatten();
            let styles = cx.sheets.counter_styles();
            resolve_onto(&mut working, &declared, counters, true, lang, styles)
        }
        None => working.content = fallback,
    }

    // Skip entirely if the pseudo-element has nothing to contribute. A
    // marker without content is no box (CSS Lists 3 §3.2).
    if (sorted.is_empty() || marker) && working.content.is_none() && !letter {
        return None;
    }
    Some(working)
}

/// The legacy `before_content` / `after_content` text of `id`'s
/// `target` box, used when no rule declares `content`.
fn legacy_content(dom: &Dom<TuiExt>, id: NodeId, target: &PseudoElementTarget) -> Option<String> {
    dom.node(id).ext().and_then(|e| match target {
        PseudoElementTarget::Before => e.before_content.clone(),
        PseudoElementTarget::After => e.after_content.clone(),
        // `::backdrop`, `::selection`, `::scrollbar`, and
        // `::scrollbar-thumb` have no legacy `before_content`-style
        // field — they're purely style-driven. No fallback content.
        PseudoElementTarget::Backdrop
        | PseudoElementTarget::Selection
        | PseudoElementTarget::Scrollbar
        | PseudoElementTarget::ScrollbarThumb
        | PseudoElementTarget::ScrollbarThumbVertical
        | PseudoElementTarget::ScrollbarThumbHorizontal
        | PseudoElementTarget::Placeholder
        | PseudoElementTarget::None => None,
        // `PseudoElementTarget` is `#[non_exhaustive]`: a later
        // pseudo-element has no legacy content field either.
        _ => None,
    })
}

/// The marker text `style`'s `list-style-type` makes for the `list-item`
/// counter in scope (CSS Lists 3 §3.4): the counter in the style, between
/// the style's prefix and suffix, or the string as written; `None` for
/// `none`. (Layout writes a marker hanging on the right in visual order,
/// `inline::markers::visual_rtl`.)
pub(super) fn marker_text(
    style: &ComputedStyle,
    counters: &super::counters::CounterState,
    styles: &rdom_style::counters::CounterStyleRegistry,
) -> Option<String> {
    use crate::layout::ListStyleType;
    let rtl = style.text_direction == crate::layout::TextDirection::Rtl;
    match &style.list_style_type {
        ListStyleType::Style(counter_style) => {
            let value = counters.value("list-item");
            Some(counter_style.marker_text_with(value, rtl, styles))
        }
        ListStyleType::String(s) => Some(s.to_string()),
        _ => None,
    }
}
