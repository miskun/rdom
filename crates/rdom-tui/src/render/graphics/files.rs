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

/// How long a terminal that reads files may take to.
pub(crate) const OVERDUE: Duration = Duration::from_secs(10);

#[derive(Debug)]
struct Unread {
    path: PathBuf,
    bytes: usize,
    since: Instant,
}

/// The files written and not known to be read.
#[derive(Debug)]
pub(crate) struct Files(Mutex<Vec<Unread>>);

/// This process's: the panic hook, which deletes them, has no `App` to ask.
pub(crate) static FILES: Files = Files::new();

impl Files {
    pub(super) const fn new() -> Self {
        Files(Mutex::new(Vec::new()))
    }

    /// Never held while a file is touched: leaving TUI mode must get it.
    fn unread(&self) -> MutexGuard<'_, Vec<Unread>> {
        // Whole after any panic: each change is one push, retain or take.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `pixels` as a new file in `dir`, which only this user can read.
    pub(super) fn write(&self, dir: &Path, pixels: &[u8]) -> io::Result<PathBuf> {
        let waiting: usize = self.unread().iter().map(|f| f.bytes).sum();
        if waiting + pixels.len() > MAX_UNREAD {
            return Err(io::Error::other("the terminal has files to read"));
        }
        // The protocol asks for the words; the number cannot be guessed.
        let name = RandomState::new().build_hasher().finish();
        let name = format!("rdom-tty-graphics-protocol-{name:016x}");
        let path = std::path::absolute(dir)?.join(name);
        // Listed first: a panic from here on still deletes it.
        self.unread().push(Unread {
            path: path.clone(),
            bytes: pixels.len(),
            since: Instant::now(),
        });
        let made = create(&path, pixels);
        if made.is_err() {
            self.unread().retain(|f| f.path != path);
        }
        made.map(|()| path)
    }

    /// Delete one the terminal has answered for.
    pub(super) fn remove(&self, path: &Path) {
        self.unread().retain(|f| f.path != path);
        // Gone already where the terminal read it.
        let _ = fs::remove_file(path);
    }

    /// Forget the files read since. Whether one has lain unread for
    /// `patience`: the terminal does not read them after all.
    pub(super) fn overdue(&self, patience: Duration) -> bool {
        let listed: Vec<PathBuf> = self.unread().iter().map(|f| f.path.clone()).collect();
        let is_gone = |p: &PathBuf| {
            let found = fs::symlink_metadata(p);
            found.is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
        };
        let gone: Vec<PathBuf> = listed.into_iter().filter(is_gone).collect();
        let mut files = self.unread();
        files.retain(|f| !gone.contains(&f.path));
        files.iter().any(|f| f.since.elapsed() >= patience)
    }

    /// Delete the files not read: TUI mode is left, or files are given up.
    pub(crate) fn remove_all(&self) {
        // Not waited for: the panic hook may run while this thread holds it.
        let files = match self.0.try_lock() {
            Ok(mut files) => std::mem::take(&mut *files),
            Err(TryLockError::Poisoned(e)) => std::mem::take(&mut *e.into_inner()),
            Err(TryLockError::WouldBlock) => return,
        };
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
mod tests;
