//! The `navigate` event's payload ([`NavigateDetail`], HTML §7.2.7.6).

use crate::{AbortSignal, Location};

/// `navigate` event payload (`NavigateEvent`, HTML §7.2.7.6): where the app
/// is about to go. The event is cancelable, and canceled nothing changes.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct NavigateDetail {
    /// Where to.
    pub destination: Location,
    /// Where the app is, once it shows a screen: `None` for the first one,
    /// at the start.
    pub from: Option<Location>,
    /// How the history changes.
    pub navigation_type: NavigationType,
    /// The entry a traversal goes to (`destination.key`); `None` for an
    /// entry not made yet.
    pub key: Option<NavigationKey>,
    /// Only the fragment differs from the current location, so the screen is
    /// the same (`hashChange`).
    pub hash_change: bool,
    /// The person did it, with a link or a key, not code (`userInitiated`).
    pub user_initiated: bool,
    /// Aborts when the app leaves the destination, and when this navigation
    /// does not get there. For work that ends with the screen.
    pub signal: AbortSignal,
}

impl NavigateDetail {
    /// A navigation of code to `destination`, which another page shows.
    pub fn new(
        destination: Location,
        navigation_type: NavigationType,
        signal: AbortSignal,
    ) -> Self {
        Self {
            destination,
            from: None,
            navigation_type,
            key: None,
            hash_change: false,
            user_initiated: false,
            signal,
        }
    }
}

/// How a navigation changes the history (`NavigationType`, HTML §7.2.7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NavigationType {
    /// A new entry after the current one; those that were there go.
    Push,
    /// The current entry becomes another.
    Replace,
    /// The current entry again.
    Reload,
    /// To an entry there is: back, forward.
    Traverse,
}

/// Names an entry of the history (`NavigationHistoryEntry.key`), also after
/// others came and went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NavigationKey(u64);

impl NavigationKey {
    /// For the backend that keeps the entries.
    pub fn from_raw(raw: u64) -> Self {
        Self(raw)
    }
}
