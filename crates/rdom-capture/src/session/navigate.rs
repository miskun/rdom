//! Going to another screen ([`Session::navigate`]), as the app's own links do
//! (`specs/NAVIGATION.md`).

use rdom_tui::TuiDocAccessors;

use super::log::Step;
use super::{Change, Session, SessionError};
use crate::app::CaptureApp;

impl<A: CaptureApp> Session<A> {
    /// Go to `href` (`/notes/2/edit`, or relative to where the app is), as a
    /// link with it would, and draw the frame. The app's `navigate` listener
    /// shows the screen. One that loads something is not all there yet:
    /// [`Change::pending_tasks`] says so, and [`settle`](Self::settle) waits.
    ///
    /// [`SessionError::NotNavigated`] when the app did not go there: a
    /// listener canceled it or went elsewhere. The listener ran, so the step
    /// is in the log all the same, and a fork takes it again. An `href` for
    /// another program (`https://…`) is [`SessionError::InvalidInput`], and
    /// nothing ran.
    pub fn navigate(&mut self, href: &str) -> Result<Change, SessionError> {
        let app = self.app()?;
        if app.dom().location().join(href).is_none() {
            return Err(SessionError::InvalidInput(format!(
                "navigate to {href:?}: not a location in the app"
            )));
        }
        let before = app.terminal().buffer().clone();
        let mut answer = Ok(());
        self.step(|o| {
            answer = o.app.navigate(href);
            o.app.advance(0)?;
            Ok(())
        })?;
        let change = self.change_since(&before);
        let o = self.open.as_mut().expect("a step leaves the app open");
        if answer.is_err() {
            o.refused.push(o.log.len());
        }
        o.log.push(Step::Navigate { href: href.into() });
        answer.map_err(|why| SessionError::NotNavigated {
            href: href.to_string(),
            why,
            location: o.app.dom().location().href(),
        })?;
        Ok(change)
    }
}
