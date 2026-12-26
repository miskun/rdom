//! What rdom's own tests see of an [`App`]'s insides.

use super::{App, redraw};
use crate::render::backend::Backend;

impl<B: Backend> App<B> {
    /// The pipeline stages run since the last call, and reset them.
    pub(crate) fn take_frame_stats(&mut self) -> redraw::FrameStats {
        std::mem::take(&mut self.frame_stats)
    }

    pub(crate) fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// Mutable access to the animation registry — lets tests
    /// inject a `PendingEvent` and drive
    /// `dispatch_animation_events` without setting up a real-
    /// time-driven transition.
    pub(crate) fn animations_mut_for_test(
        &mut self,
    ) -> &mut crate::runtime::animation::AnimationRegistry {
        &mut self.animations
    }

    /// Test-only alias for the private dispatch helper.
    pub(crate) fn dispatch_animation_events_for_test(&mut self) {
        self.dispatch_animation_events();
    }
}
