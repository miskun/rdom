//! The threads that load pictures: up to [`MAX_THREADS`], started when a
//! job first needs one, ended when the `App` goes. They are not joined: a
//! loader stuck on a network must not keep the app from exiting.

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use super::{ImageLoadError, ImageSources, fetch};
use crate::runtime::app::handle::AppShared;
use crate::runtime::builtins::image::ImageData;

/// How many pictures load at a time — also what bounds the memory loading
/// takes (`decode::MAX_DECODED_BYTES`).
const MAX_THREADS: usize = 4;

struct Job {
    id: u64,
    src: String,
    from: ImageSources,
}

/// A finished job.
pub(crate) struct Done {
    pub(crate) id: u64,
    pub(crate) result: Result<ImageData, ImageLoadError>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next job, waiting for one; `None` once the `App` is gone.
    fn next(&self) -> Option<Job> {
        let mut queue = self.queue();
        loop {
            if queue.closed {
                return None;
            }
            if let Some(job) = queue.jobs.pop_front() {
                return Some(job);
            }
            queue = self.changed.wait(queue).unwrap_or_else(|e| e.into_inner());
        }
    }
}

pub(crate) struct Workers {
    shared: Arc<Shared>,
    done: Receiver<Done>,
    send: Sender<Done>,
    threads: usize,
    /// Jobs submitted, not cancelled and not yet taken.
    pending: usize,
}

impl Default for Workers {
    fn default() -> Self {
        let (send, done) = channel();
        Self {
            shared: Arc::default(),
            done,
            send,
            threads: 0,
            pending: 0,
        }
    }
}

impl Workers {
    /// Load `src`; `app` is woken when it is done.
    pub(crate) fn submit(
        &mut self,
        id: u64,
        src: String,
        from: ImageSources,
        app: &Arc<AppShared>,
    ) {
        self.pending += 1;
        if self.threads < MAX_THREADS && self.threads < self.pending {
            let (shared, send) = (self.shared.clone(), self.send.clone());
            let app = app.clone();
            let started = std::thread::Builder::new()
                .name("rdom-image".into())
                .spawn(move || {
                    while let Some(job) = shared.next() {
                        let result = fetch(&job.src, &job.from);
                        if send.send(Done { id: job.id, result }).is_err() {
                            return;
                        }
                        app.wake();
                    }
                });
            match started {
                Ok(_) => self.threads += 1,
                // The system has no thread to give: the picture is one the
                // app does without.
                Err(e) if self.threads == 0 => {
                    let result = Err(ImageLoadError::NoThread(e.to_string()));
                    let _ = self.send.send(Done { id, result });
                    return;
                }
                Err(_) => {}
            }
        }
        self.shared.queue().jobs.push_back(Job { id, src, from });
        self.shared.changed.notify_one();
    }

    /// Drop a job no thread has started. One that has started runs on, and
    /// its result is taken like any other.
    pub(crate) fn cancel(&mut self, id: u64) -> bool {
        let mut queue = self.shared.queue();
        let before = queue.jobs.len();
        queue.jobs.retain(|job| job.id != id);
        let dropped = before - queue.jobs.len();
        self.pending -= dropped;
        dropped > 0
    }

    /// The jobs finished since the last call, in the order they were
    /// submitted, waiting for those of `wait_for`: jobs submitted, not
    /// cancelled and not yet taken.
    pub(crate) fn take(&mut self, wait_for: &[u64]) -> Vec<Done> {
        let mut out: Vec<Done> = Vec::new();
        let mut left = wait_for.len();
        while self.pending > 0 {
            let next = if left > 0 {
                self.done.recv().ok()
            } else {
                self.done.try_recv().ok()
            };
            let Some(done) = next else { break };
            self.pending -= 1;
            left -= usize::from(wait_for.contains(&done.id));
            out.push(done);
        }
        out.sort_by_key(|done| done.id);
        out
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        let mut queue = self.shared.queue();
        queue.closed = true;
        queue.jobs.clear();
        drop(queue);
        self.shared.changed.notify_all();
    }
}
