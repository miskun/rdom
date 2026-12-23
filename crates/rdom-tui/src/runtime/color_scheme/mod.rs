//! The terminal's color scheme (CSS Color Adjust 1 §2.1: the
//! document's preferred scheme, which `light-dark()` and — with C14 —
//! `prefers-color-scheme` follow).
//!
//! At startup the `App` asks the terminal for its background color
//! with OSC 11 and takes the scheme that background calls for
//! (`ColorScheme::for_background`); a terminal that does not answer
//! leaves the default, dark. The wait is 200 ms for a reply to begin,
//! and up to 800 ms more once one has (`reply::wait_left`). The replies
//! are read through the App's input reader (`runtime::input`), so keys
//! typed meanwhile are kept for the event loop, and a reply later than
//! the wait is still consumed (the App takes its background). An app
//! sets the scheme itself with `App::with_color_scheme` (which skips
//! that query) or changes it with `App::set_color_scheme`.
//!
//! Theme changes: `App::run` enables DEC mode 2031 on Unix, and the
//! input reader parses its reports (`CSI ? 997 ; 1|2 n`) into the new
//! scheme.
//!
//! The same exchange asks whether the terminal reads pictures from files
//! (`render::graphics::files`).
//!
//! - `reply` — the queries' exchange and its wait (pure).

pub(crate) mod reply;

use std::time::Duration;

use crate::runtime::input::InputReader;

/// How long the startup query waits for a reply to begin.
pub(crate) const QUERY_TIMEOUT: Duration = Duration::from_millis(200);

/// How much longer it waits once a reply has begun arriving, for the
/// rest of it (a slow link delivers it in pieces).
pub(crate) const REPLY_GRACE: Duration = Duration::from_millis(800);

/// Send `queries`, then DA1, and read the replies through `input` until
/// DA1 answers or the wait ends ([`reply::wait_left`]: `timeout`, plus
/// [`REPLY_GRACE`] once a reply has begun). Inputs that are not replies
/// (keys typed during the wait) are put back into `input` for the event
/// loop.
///
/// Must run with the terminal in raw mode, stdout being a terminal.
#[cfg(unix)]
pub(crate) fn ask(input: &mut InputReader, queries: &[u8], timeout: Duration) -> reply::Replies {
    use std::io::Write;
    use std::time::Instant;

    let mut replies = reply::Replies::default();
    let mut stdout = std::io::stdout();
    let asked = stdout
        .write_all(&[queries, reply::LAST].concat())
        .and_then(|()| stdout.flush());
    if asked.is_err() {
        return replies;
    }
    let start = Instant::now();
    let mut held = Vec::new();
    loop {
        let left = reply::wait_left(
            Instant::now(),
            start,
            &replies,
            input.in_sequence(),
            timeout,
            REPLY_GRACE,
        );
        if left.is_zero() {
            break;
        }
        if input.poll(left).is_err() {
            break;
        }
        while let Some(next) = input.next() {
            held.extend(replies.take(next));
        }
    }
    input.unread(held);
    replies
}
