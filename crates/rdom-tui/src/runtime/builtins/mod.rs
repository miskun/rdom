//! Built-in element default behaviors — one module per HTML
//! element that ships with opinionated keyboard / click / attribute
//! defaults.
//!
//! ## Landing pattern
//!
//! Each builtin is a small module that installs a root-level
//! event listener at `App::build` time. The listener walks up
//! from the event target to find the owning element (if any) and
//! runs the default action **after** author listeners have had a
//! chance to call `event.prevent_default`. This matches browser
//! behavior and keeps default actions out of the per-element
//! construction path — no setup hook, no registry, no per-node
//! listener bookkeeping.
//!
//! ## Roster
//!
//! - `inline_chrome` — the table of paint-time text substitutions
//!   (gauge bar, closed dropdown label, password mask) the paint pass
//!   asks for instead of reading builtin state itself.
//! - `a_href` — scheme-based click dispatch. External URLs shell
//!   out via [`UrlOpener`]; internal schemes are a no-op (apps
//!   route via their own `click` listener).
//!
//! [`UrlOpener`]: crate::runtime::url_opener::UrlOpener

pub mod a_href;
pub mod button;
pub mod canvas;
pub mod details;
pub mod dialog;
pub mod form;
pub(crate) mod form_state;
pub mod gauge;
pub mod image;
pub(crate) mod inline_chrome;
pub mod input;
pub mod label;
pub mod number;
pub mod popover;
pub mod range;
pub mod select;
pub mod toggle;
pub mod tree;
pub mod validation;

use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// Fire the `click` an element's activation key stands for (HTML
/// §6.4.3 "fire a synthetic pointer event"), at the element.
pub(crate) fn synthetic_click(dom: &mut crate::TuiDom, id: rdom_core::NodeId) {
    let mut click = crate::TuiEvent::click(MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: 0,
        row: 0,
        modifiers: KeyModifiers::empty(),
    });
    click.event = click.event.clone().with_synthetic(true);
    crate::tui_event::dispatch_to_live(dom, id, &mut click);
}

/// The interactive content (HTML §3.2.5.2.7) a click at `target` is for,
/// where that is inside `container`: a link or a control in a `<label>` or
/// a `<summary>` has the click to itself.
pub(crate) fn interactive_inside(
    dom: &crate::TuiDom,
    target: rdom_core::NodeId,
    container: rdom_core::NodeId,
) -> Option<rdom_core::NodeId> {
    let mut at = Some(target);
    while let Some(id) = at.filter(|&id| id != container) {
        let node = dom.node(id);
        let interactive = match node.tag_name() {
            Some("a") => node.has_attribute("href"),
            Some("button" | "input" | "select" | "textarea" | "details" | "label") => true,
            _ => false,
        };
        if interactive {
            return Some(id);
        }
        at = node.parent_node().map(|p| p.id());
    }
    None
}
