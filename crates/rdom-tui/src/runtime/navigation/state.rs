//! The document's history, and what is under way in it.

use std::rc::Weak;

use rdom_core::{AbortController, AbortSignal, Location, NavigationKey, NavigationType};

use super::restore::Before;
use super::steps::To;
use super::{Handler, NavigateOptions, NavigationEntry};
use crate::TuiDom;
use crate::runtime::builtins::a_href::SharedOpener;
use crate::runtime::tasks::{self, TaskId};
use crate::runtime::timers::{self, SharedScheduler};

/// As in Chromium.
const MAX_ENTRIES: usize = 50;

/// Opens what is not in the app (document data).
pub(crate) struct Opener(pub SharedOpener);

/// The document's history, and the navigation under way (document data).
pub(crate) struct State {
    /// Never empty.
    pub(super) entries: Vec<NavigationEntry>,
    pub(super) current: usize,
    /// For keys and navigations.
    pub(super) next: u64,
    /// Where the app was asked to start.
    pub(super) start: Location,
    /// The screen of the first entry was shown, or nobody shows it.
    pub(super) started: bool,
    /// The `navigate` event that has its listeners run.
    pub(super) asking: Option<Asking>,
    pub(super) in_round: u32,
    /// How many navigations changed the location.
    pub(super) committed: u64,
    /// `click()` of the app has its listeners run.
    pub(super) by_code: bool,
    /// The current screen's.
    pub(super) screen: AbortController,
    /// The last navigation's that nobody intercepted.
    pub(super) visit: AbortController,
    pub(super) loading: Option<Loading>,
    /// The handlers that have not ended, also those of screens left.
    pub(super) handlers: Vec<TaskId>,
    /// The `App`'s. Weak: its tasks hold the DOM's handles.
    pub(super) scheduler: Option<Weak<std::cell::RefCell<timers::Scheduler>>>,
}

pub(super) struct Asking {
    pub(super) signal: AbortSignal,
    pub(super) handlers: Vec<Handler>,
    /// A listener went elsewhere: next, once all have run. Not at once, as
    /// a listener that runs is not called again.
    pub(super) redirect: Option<(To, bool)>,
}

/// A screen whose handlers have not all ended.
pub(super) struct Loading {
    pub(super) id: u64,
    /// None: it waits for the frame that styles it.
    pub(super) left: usize,
    pub(super) restores: bool,
    pub(super) before: Before,
}

impl Default for State {
    fn default() -> Self {
        Self {
            entries: vec![NavigationEntry {
                key: NavigationKey::from_raw(0),
                location: Location::default(),
                state: None,
                saved: None,
            }],
            current: 0,
            next: 1,
            start: Location::default(),
            started: true,
            asking: None,
            in_round: 0,
            committed: 0,
            by_code: false,
            screen: AbortController::new(),
            visit: AbortController::new(),
            loading: None,
            handlers: Vec::new(),
            scheduler: None,
        }
    }
}

impl State {
    pub(super) fn here(&self) -> &NavigationEntry {
        &self.entries[self.current]
    }

    pub(super) fn here_mut(&mut self) -> &mut NavigationEntry {
        &mut self.entries[self.current]
    }

    pub(super) fn beside(&self, by: isize) -> Option<NavigationKey> {
        let at = self.current.checked_add_signed(by)?;
        self.entries.get(at).map(|e| e.key)
    }

    pub(super) fn index(&self, key: NavigationKey) -> Option<usize> {
        self.entries.iter().position(|e| e.key == key)
    }

    pub(super) fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    pub(super) fn scheduler(&self) -> Option<SharedScheduler> {
        self.scheduler.as_ref()?.upgrade()
    }

    /// Whether a handler of a screen that was not shown yet has its turn.
    pub(super) fn in_handler(&self) -> bool {
        let running = self.scheduler().and_then(|s| tasks::running(&s));
        self.loading.is_some() && running.is_some_and(|t| self.handlers.contains(&t))
    }

    /// Put `location` into the history. A `Push` cuts off what was after.
    pub(super) fn enter(
        &mut self,
        kind: NavigationType,
        location: Location,
        options: NavigateOptions,
    ) {
        let entry = NavigationEntry {
            key: NavigationKey::from_raw(self.number()),
            location,
            state: options.state,
            saved: None,
        };
        if kind == NavigationType::Replace {
            // The slot is the same, and so is its key (HTML §7.2.7.4).
            let key = self.here().key;
            // What Back is about to restore is still to come.
            let saved = match self.loading {
                Some(_) => self.here().saved.clone(),
                None => None,
            };
            *self.here_mut() = NavigationEntry {
                key,
                saved,
                ..entry
            };
            return;
        }
        self.entries.truncate(self.current + 1);
        self.entries.push(entry);
        if self.entries.len() > MAX_ENTRIES {
            self.entries.remove(0);
        }
        self.current = self.entries.len() - 1;
    }
}

pub(crate) fn state(dom: &mut TuiDom) -> &mut State {
    if dom.document_data::<State>().is_none() {
        dom.set_document_data(State::default());
    }
    dom.document_data_mut().expect("set above")
}
