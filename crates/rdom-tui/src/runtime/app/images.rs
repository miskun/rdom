//! The [`App`]'s `<img src>`s (IMAGES, `specs/IMAGES.md`): its options, and
//! the step of each frame that starts the loads the document asks for and
//! hands over those that finished. The elements' side is
//! `builtins::image::load`; reading and decoding, `image_loader`.
//!
//! An app on the wall clock never waits for a picture. One on a virtual
//! clock, or recording, waits for all of them in the frame that asked:
//! what each frame shows then depends on the pictures alone, not on how
//! long a disk took.

use std::path::PathBuf;
use std::sync::Arc;

use super::App;
use crate::render::backend::Backend;
use crate::runtime::builtins::image::WeakImage;
use crate::runtime::builtins::image::load::{self, Target};
use crate::runtime::image_loader::worker::Workers;
use crate::runtime::image_loader::{ImageLoader, ImageSources};

/// The loads under way and what they load from.
#[derive(Default)]
pub(super) struct ImageLoads {
    from: ImageSources,
    workers: Workers,
    under_way: Vec<(u64, Vec<Target>)>,
    jobs: u64,
    /// The pictures loaded that can go without their pixels.
    loaded: Vec<WeakImage>,
}

/// How many times over a frame that waits loads what the `load` and `error`
/// listeners ask for: a fallback, and a fallback's; not for ever.
const ROUNDS: usize = 8;

impl<B: Backend> App<B> {
    /// Load the `<img src>`s rdom does not load itself through `loader`:
    /// every scheme but `file:` and `data:`. Without one they are an
    /// `error`. It runs on a background thread
    /// ([`ImageLoader`]).
    ///
    /// ```
    /// use rdom_tui::runtime::builtins::image::{ImageStatus, status};
    /// use rdom_tui::{App, ImageData, Stylesheet, Terminal, TestBackend, TuiDom};
    ///
    /// let mut dom = TuiDom::new();
    /// let img = dom.create_element("img");
    /// dom.set_attribute(img, "src", "swatch:ff8000").unwrap();
    /// dom.append_child(dom.root(), img).unwrap();
    ///
    /// let terminal = Terminal::new(TestBackend::new(20, 5)).unwrap();
    /// let mut app = App::with_backend(dom, Stylesheet::bare(), terminal)
    ///     .unwrap()
    ///     .with_virtual_clock()
    ///     .with_image_loader(|src: &str| {
    ///         let hex = src.strip_prefix("swatch:").ok_or("not a swatch")?;
    ///         let rgb = u32::from_str_radix(hex, 16).map_err(|e| e.to_string())?;
    ///         let [_, r, g, b] = rgb.to_be_bytes();
    ///         let pixels = [r, g, b, 255].repeat(16 * 16);
    ///         Ok(ImageData::new(16, 16, pixels).unwrap().into())
    ///     });
    /// app.draw_if_dirty().unwrap();
    /// assert_eq!(status(app.dom(), img), ImageStatus::Ready);
    /// ```
    pub fn with_image_loader(mut self, loader: impl ImageLoader + 'static) -> Self {
        self.images.from.loader = Some(Arc::new(loader));
        self
    }

    /// Where the relative paths of `<img src>` start. Default: the
    /// process's working directory. It may be on a network share, which on
    /// Windows a `src` itself may not name.
    pub fn with_image_base(mut self, dir: impl Into<PathBuf>) -> Self {
        self.images.from.base = Some(dir.into());
        self
    }

    /// Whether an `<img src>` is loading. An app that runs its own event
    /// loop calls [`draw_if_dirty`](Self::draw_if_dirty) again while one
    /// is, input or not: that shows it when it is ready.
    /// [`run`](App::run) does.
    pub fn images_loading(&self) -> bool {
        !self.images.under_way.is_empty()
    }

    /// Start the loads the document asked for since the last frame and hand
    /// over the finished ones: before the frame's style, so it shows them
    /// and what their `load` and `error` listeners change.
    pub(super) fn service_images(&mut self) {
        let wait = self.virtual_clock || self.recorder.is_some();
        for _ in 0..ROUNDS {
            self.start_image_loads();
            let images = &mut self.images;
            let wait_for: Vec<u64> = match wait {
                true => images.under_way.iter().map(|(job, _)| *job).collect(),
                false => Vec::new(),
            };
            let mut delivered = false;
            for done in images.workers.take(&wait_for) {
                // Not there: nothing waits for it any more.
                let Some(at) = images.under_way.iter().position(|(job, _)| *job == done.id) else {
                    continue;
                };
                let (_, targets) = images.under_way.swap_remove(at);
                if let Ok(data) = &done.result
                    && data.is_loaded()
                {
                    images.loaded.push(data.watch());
                }
                delivered |= load::deliver(&mut self.dom, &targets, &done.result);
            }
            if !delivered {
                return;
            }
            // Listeners ran: code this frame's checks must see.
            self.prelude.touched = true;
        }
    }

    /// Let the pixels go of the loaded pictures that the last frame does not
    /// show large, once it is all on its way (`IMG-MEMORY-1`).
    pub(super) fn release_pictures(&mut self) {
        let mut holding = Vec::new();
        self.images.loaded.retain(|weak| {
            let data = weak.get();
            holding.extend(data.iter().filter(|d| d.holds_pixels()).cloned());
            data.is_some()
        });
        if holding.is_empty() {
            return;
        }
        let Some(large) = self.terminal.large_pictures() else {
            return;
        };
        for data in holding {
            if !large.iter().any(|d| d.is(&data)) {
                data.release();
            }
        }
    }

    /// Load the sources asked for since the last call, and forget the loads
    /// nothing waits for any more.
    fn start_image_loads(&mut self) {
        let images = &mut self.images;
        for (src, targets) in load::take_wanted(&mut self.dom) {
            images.jobs += 1;
            let (job, from) = (images.jobs, images.from.clone());
            images.workers.submit(job, src, from, &self.shared);
            images.under_way.push((job, targets));
        }
        // A viewer stepping through pictures asks for the next before the
        // last has started: that one is not loaded at all.
        let (dom, workers) = (&self.dom, &mut images.workers);
        images.under_way.retain(|(job, targets)| {
            let waiting = targets.iter().any(|&t| load::is_waiting(dom, t));
            if !waiting {
                workers.cancel(*job);
            }
            waiting
        });
    }
}
