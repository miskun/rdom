//! Navigation on an [`App`]'s side (`runtime::navigation`): where it starts,
//! and going elsewhere without a person at the keyboard.

use super::App;
use crate::render::backend::Backend;
use crate::runtime::navigation::{NavigateOptions, NavigationError, steps};
use crate::runtime::timers::SchedulerGuard;

impl<B: Backend> App<B> {
    /// Start at `href` (`/pods/web`), not at `/`: from the command line, say.
    /// The app's `navigate` listener shows it before the first frame. An
    /// error for one that is not a location in an app (`https://…`).
    pub fn with_location(mut self, href: &str) -> Result<Self, NavigationError> {
        steps::start_at(&mut self.dom, href)?;
        self.note_unreplayable("the location was given after the recorder");
        Ok(self)
    }

    /// Go to `href` as [`Navigation::navigate`] does, for **headless drivers
    /// and tests**; a listener has `ctx.dom.navigation()`. The screen's
    /// handler has had its first turn when it returns. A redirect answers
    /// `Canceled`, as the app did not go to `href`.
    ///
    /// [`Navigation::navigate`]: crate::Navigation::navigate
    pub fn navigate(&mut self, href: &str) -> Result<(), NavigationError> {
        self.start();
        self.note_unreplayable("the program navigated (App::navigate)");
        let _current = SchedulerGuard::install(&self.scheduler);
        steps::new_round(&mut self.dom);
        let answer = steps::to_href(&mut self.dom, href, NavigateOptions::new(), false);
        self.prelude.touched = true;
        self.checkpoint();
        answer
    }

    /// Show the first screen, once, whatever drives the app first.
    pub(super) fn start(&mut self) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        let _current = SchedulerGuard::install(&self.scheduler);
        steps::start(&mut self.dom);
        self.checkpoint();
    }

    /// A screen that came with styles of its own gets its scroll and its
    /// focus once they are known, in the frame that shows it.
    pub(super) fn settle_screen(&mut self) -> std::io::Result<()> {
        while steps::unsettled(&self.dom) {
            self.checkpoint();
            self.terminal.autoresize()?;
            let area = self.terminal.buffer().area;
            self.cascade_and_layout(area);
            steps::settle(&mut self.dom, None);
            self.checkpoint();
        }
        Ok(())
    }
}
