//! Waiting for the app's async tasks ([`Session::settle`]): the one step that
//! takes real time, as what a task waits for is outside the session.

use std::time::Duration;

use super::log::Step;
use super::{Change, Session, SessionError};
use crate::app::CaptureApp;

/// The longest [`Session::settle`] waits: a minute.
pub const MAX_SETTLE_MS: u64 = 60 * 1000;

impl<A: CaptureApp> Session<A> {
    /// Wait in real time, at most `limit_ms` ([`MAX_SETTLE_MS`]), until the
    /// app's tasks have ended, and draw what they changed. The virtual clock
    /// stands still, so one that waits for a timer needs an
    /// [`advance`](Self::advance). [`Change::pending_tasks`] says how many
    /// are left: none, or the limit passed.
    ///
    /// A [`fork`](Self::fork) and a variant wait again, as long as it takes
    /// them; tasks that never end take the whole limit each time.
    ///
    /// It counts tasks only (`TuiTimers::spawn`): a thread that hands its
    /// result over with `AppHandle::inject` is not known here.
    pub fn settle(&mut self, limit_ms: u64) -> Result<Change, SessionError> {
        if limit_ms > MAX_SETTLE_MS {
            return Err(SessionError::InvalidInput(format!(
                "settle within {limit_ms} ms: at most {MAX_SETTLE_MS} (a minute) per step"
            )));
        }
        let before = self.app()?.terminal().buffer().clone();
        self.step(|o| {
            let limit = Duration::from_millis(limit_ms);
            o.app.wait_until(limit, |app| app.pending_tasks() == 0)?;
            Ok(())
        })?;
        self.record(Step::Settle { limit_ms });
        Ok(self.change_since(&before))
    }
}
