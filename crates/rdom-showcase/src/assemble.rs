//! The showcase wired up: the shell, the `navigate` listener that shows the
//! demos, the sidebar and status-bar listeners — everything but the `App`.
//! The binary (`main.rs`) and the capture sessions ([`crate::capture`]) both
//! start here, so a capture shows exactly what the binary shows.

use rdom_tui::TuiDom;

use crate::{
    ShellHandles, build_shell, wire_focus_hints, wire_mouse_position_indicator, wire_screens,
    wire_scroll_indicator, wire_sidebar_click,
};

/// Build the showcase into `dom`. Give the `App` the shell's base
/// stylesheet; it shows the demo of its location, `/` without another
/// ([`rdom_tui::App::with_location`]).
pub fn assemble(dom: &mut TuiDom) -> ShellHandles {
    let shell = build_shell(dom);
    // The one place that shows a demo, whatever led there.
    wire_screens(dom, shell);
    // A row of the sidebar leads to its demo.
    wire_sidebar_click(dom, shell.sidebar);
    // The scroll position of what scrolls in `<main>`, in the LEFT slot of
    // the status bar, over the hints.
    wire_scroll_indicator(dom, shell.main, shell.status_bar_hints);
    // The mouse position in the RIGHT slot: a gauge that says whether motion
    // events flow (the numbers change) or not.
    wire_mouse_position_indicator(dom, shell.status_bar_mouse_pos);
    // The keyboard hints in the LEFT slot, for what has the focus.
    wire_focus_hints(dom, shell.status_bar_hints);
    shell
}
