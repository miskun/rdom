//! Pixels handed over as temporary files, for a terminal on the same
//! machine: many times faster than through its input. The terminal deletes
//! a file as it opens it, so one that is gone was read.
//!
//! The files not yet read are listed process-wide, as `uploads` lists the
//! images, for the panic hook to delete.

use std::collections::hash_map::RandomState;
use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// The most bytes that lie unread.
const MAX_UNREAD: usize = 256 << 20;

/// How long leaving the terminal waits for a file being written: a tile's
/// few million pixels, on a slow disk.
const MAX_WAIT_MS: u32 = 200;

/// How long a terminal that reads files may take to.
pub(crate) const OVERDUE: Duration = Duration::from_secs(10);

#[derive(Debug)]
struct Unread {
    path: PathBuf,
    bytes: usize,
    /// Whether it is still being written.
    writing: bool,
    /// When the terminal was told of it.
    since: Option<Instant>,
}

#[derive(Debug)]
struct Listed {
    files: Vec<Unread>,
    /// Whether the terminal is left: a thread making a tile then makes no
    /// file any more.
    closed: bool,
}

/// The files written and not known to be read.
#[derive(Debug)]
pub(crate) struct Files(Mutex<Listed>);

/// This process's: the panic hook, which deletes them, has no `App` to ask.
pub(crate) static FILES: Files = Files::new();

impl Files {
    pub(super) const fn new() -> Self {
        Files(Mutex::new(Listed {
            files: Vec::new(),
            closed: false,
        }))
    }

    /// Never held while a file is touched: leaving TUI mode must get it.
    fn listed(&self) -> MutexGuard<'_, Listed> {
        // Whole after any panic: each change is one push, retain or take.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `pixels` as a new file in `dir`, which only this user can read.
    pub(super) fn write(&self, dir: &Path, pixels: &[u8]) -> io::Result<PathBuf> {
        // The protocol asks for the words; the number cannot be guessed.
        let name = RandomState::new().build_hasher().finish();
        let name = format!("rdom-tty-graphics-protocol-{name:016x}");
        let path = std::path::absolute(dir)?.join(name);
        // Listed first: a panic from here on still deletes it.
        {
            let mut listed = self.listed();
            let waiting: usize = listed.files.iter().map(|f| f.bytes).sum();
            if listed.closed || waiting + pixels.len() > MAX_UNREAD {
                return Err(io::Error::other("the terminal takes no file now"));
            }
            listed.files.push(Unread {
                path: path.clone(),
                bytes: pixels.len(),
                writing: true,
                since: None,
            });
        }
        let made = create(&path, pixels);
        let mut listed = self.listed();
        let at = listed.files.iter().position(|f| f.path == path);
        match (made, at) {
            (Ok(()), Some(at)) => {
                listed.files[at].writing = false;
                Ok(path)
            }
            (Ok(()), None) => {
                drop(listed);
                // The terminal was left meanwhile, and this file missed.
                let _ = fs::remove_file(&path);
                Err(io::Error::other("the terminal was left"))
            }
            (Err(e), at) => {
                at.map(|at| listed.files.swap_remove(at));
                Err(e)
            }
        }
    }

    /// The terminal is told of the file at `path` now.
    pub(super) fn sent(&self, path: &Path) {
        for file in self.listed().files.iter_mut().filter(|f| f.path == path) {
            file.since = Some(Instant::now());
        }
    }

    /// Take files again after [`Self::remove_all`]: a frame is drawn.
    pub(super) fn open(&self) {
        self.listed().closed = false;
    }

    /// Delete one the terminal has answered for, or is not told of.
    pub(super) fn remove(&self, path: &Path) {
        self.listed().files.retain(|f| f.path != path);
        // Gone already where the terminal read it.
        let _ = fs::remove_file(path);
    }

    /// Forget the files read since. Whether one has lain unread for
    /// `patience`: the terminal does not read them after all.
    pub(super) fn overdue(&self, patience: Duration) -> bool {
        let told = |f: &&Unread| f.since.is_some();
        let listed: Vec<PathBuf> = {
            let listed = self.listed();
            let told = listed.files.iter().filter(told);
            told.map(|f| f.path.clone()).collect()
        };
        let is_gone = |p: &PathBuf| {
            let found = fs::symlink_metadata(p);
            found.is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        };
        let gone: Vec<PathBuf> = listed.into_iter().filter(is_gone).collect();
        let files = &mut self.listed().files;
        files.retain(|f| !gone.contains(&f.path));
        files
            .iter()
            .any(|f| f.since.is_some_and(|s| s.elapsed() >= patience))
    }

    /// Delete the files not read, and take no more until [`Self::open`]: TUI
    /// mode is left, or files are given up. One a thread is writing is
    /// waited for, as the process may end next.
    pub(crate) fn remove_all(&self) {
        let mut files = Vec::new();
        for _ in 0..MAX_WAIT_MS {
            // Not waited for: the panic hook may run while this thread
            // holds it.
            let mut listed = match self.0.try_lock() {
                Ok(listed) => listed,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(1));
                    continue;
                }
            };
            listed.closed = true;
            if listed.files.iter().any(|f| f.writing) {
                drop(listed);
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            files = std::mem::take(&mut listed.files);
            break;
        }
        if files.is_empty() {
            // One written for so long: what there is of it goes, and its
            // thread deletes the rest if it lives.
            if let Ok(mut listed) = self.0.try_lock() {
                files = std::mem::take(&mut listed.files);
            }
        }
        for file in files {
            let _ = fs::remove_file(file.path);
        }
    }
}

fn create(path: &Path, pixels: &[u8]) -> io::Result<()> {
    let mut new = OpenOptions::new();
    // Fails on a file or link already there, and so never writes to it.
    new.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
    let mut file = new.open(path)?;
    file.write_all(pixels).inspect_err(|_| {
        // A full disk: what it took is given back.
        let _ = fs::remove_file(path);
    })
}

#[cfg(test)]
#[path = "files_tests.rs"]
pub(super) mod tests;
