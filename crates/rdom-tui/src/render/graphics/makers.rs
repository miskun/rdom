//! The threads that make tiles while the app goes on: fit, effects, and the
//! escape sequences or the file. Threads of their own, as loads stuck on a
//! network would starve them (IMAGES 0.7.1, "Design: handing over tiles").

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use super::files::Files;
use super::tiles::TileAt;
use super::{Surface, kitty};
use crate::runtime::image_loader::contained;

/// The most tiles made at a time, which bounds the memory they take: none
/// waits in a queue, so what to make next is always chosen by what shows.
const MAX_THREADS: usize = 4;

/// Called when a tile is made, on the thread that made it.
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// A tile to make.
pub(super) struct Job {
    /// Which submission this is: a tile may be asked for again.
    pub(super) number: u64,
    /// The tile's image.
    pub(super) id: u32,
    pub(super) surface: Arc<Surface>,
    pub(super) tile: TileAt,
    /// The cell size in pixels.
    pub(super) cell: (u16, u16),
    /// Whether nothing of it shows yet: then it is sent by file or not at
    /// all, as inline it would be in the way of what shows next.
    pub(super) ahead: bool,
    /// Where files go, if they do.
    pub(super) dir: Option<PathBuf>,
    pub(super) files: &'static Files,
}

/// A tile ready to send.
pub(super) struct Made {
    /// The escape sequences; none for one made ahead that got no file.
    pub(super) bytes: Vec<u8>,
    /// What the terminal will hold.
    pub(super) size: usize,
    /// The file they name.
    pub(super) file: Option<PathBuf>,
}

impl Job {
    pub(super) fn make(&self) -> Made {
        let part = self.surface.part(self.tile);
        let (w, h, rgba) = self.surface.raster(part, self.cell);
        let pixels = kitty::Pixels::new((w, h), rgba);
        let cells = (part.columns, part.rows);
        let dir = self.dir.as_ref();
        let file = dir.and_then(|dir| self.files.write(dir, &pixels.bytes).ok());
        Made {
            bytes: match &file {
                Some(path) => kitty::send_file(self.id, &pixels, path, cells),
                None if self.ahead => Vec::new(),
                None => kitty::send(self.id, &pixels, cells),
            },
            size: pixels.bytes.len(),
            file,
        }
    }
}

/// A finished job: its number, and the tile unless making it panicked.
pub(super) type Done = (u64, Option<Made>);

/// The threads. They end when this goes, and are not joined.
pub(super) struct Makers {
    jobs: Sender<Job>,
    /// In a lock for `Terminal` to be `Sync`; only this side takes it.
    done: Mutex<Receiver<Done>>,
    /// How many there are.
    threads: usize,
    /// How many work.
    busy: usize,
}

impl std::fmt::Debug for Makers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Makers({}/{})", self.busy, self.threads)
    }
}

impl Makers {
    /// Threads that run `make` ([`Job::make`]). `None` where the system has
    /// none to give.
    pub(super) fn start(wake: Wake, make: fn(&Job) -> Made) -> Option<Self> {
        let (jobs, taken) = channel::<Job>();
        let (send, done) = channel();
        let taken = Arc::new(Mutex::new(taken));
        let most = std::thread::available_parallelism().map_or(1, |n| n.get());
        let mut threads = 0;
        for _ in 0..most.min(MAX_THREADS) {
            let (taken, send, wake) = (taken.clone(), send.clone(), wake.clone());
            let run = move || {
                let next = || taken.lock().unwrap_or_else(|e| e.into_inner()).recv();
                while let Ok(job) = next() {
                    let made = contained(|| make(&job)).ok();
                    let number = job.number;
                    // Before the app hears of it: the surface is let go.
                    drop(job);
                    if send.send((number, made)).is_err() {
                        return;
                    }
                    wake();
                }
            };
            let thread = std::thread::Builder::new().name("rdom-tile".into());
            threads += usize::from(thread.spawn(run).is_ok());
        }
        (threads > 0).then_some(Makers {
            jobs,
            done: Mutex::new(done),
            threads,
            busy: 0,
        })
    }

    /// How many tiles are made at a time.
    pub(super) fn threads(&self) -> usize {
        self.threads
    }

    /// Work as if there were one.
    #[cfg(test)]
    pub(super) fn one_thread(&mut self) {
        self.threads = 1;
    }

    /// Whether a thread is free.
    pub(super) fn free(&self) -> bool {
        self.busy < self.threads
    }

    /// Make `job`, on a [`free`](Self::free) thread.
    pub(super) fn submit(&mut self, job: Job) {
        // The threads outlive the sender.
        if self.jobs.send(job).is_ok() {
            self.busy += 1;
        }
    }

    /// The next finished job.
    pub(super) fn take(&mut self) -> Option<Done> {
        let done = self.done.get_mut().unwrap_or_else(|e| e.into_inner());
        let done = done.try_recv().ok()?;
        self.busy -= 1;
        Some(done)
    }
}
