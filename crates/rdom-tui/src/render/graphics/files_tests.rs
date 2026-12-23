//! Files of pixels, and every way one goes wrong (IMAGES 0.7.1, "Design:
//! handing over tiles"): each `Files` here is a test's own, in a directory
//! of its own inside `target`.

use super::super::uploads::Uploads;
use super::super::{ImageSupport, Surface};
use super::*;
use crate::render::backend::{Backend, TestBackend};
use crate::render::{Buffer, Rect};
use crate::runtime::builtins::image::ImageData;

pub(in crate::render::graphics) fn dir(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tmp")
        .join(format!("image_files-{}", std::process::id()))
        .join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(in crate::render::graphics) fn count(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().count()
}

pub(in crate::render::graphics) fn files() -> &'static Files {
    Box::leak(Box::new(Files::new()))
}

/// Only this user reads it, its path says what the protocol asks, and no
/// two are the same.
#[test]
fn a_file_is_private_and_named_anew() {
    let (dir, files) = (dir("private"), files());
    let a = files.write(&dir, b"abc").unwrap();
    let b = files.write(&dir, b"abc").unwrap();
    assert_ne!(a, b);
    assert!(a.is_absolute() && a.to_str().unwrap().contains("tty-graphics-protocol"));
    assert_eq!(fs::read(&a).unwrap(), b"abc");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&a).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    files.remove_all();
    assert_eq!(count(&dir), 0);
}

/// A file or a link planted at the name is neither written nor deleted.
#[test]
fn a_planted_file_is_left_alone() {
    let dir = dir("planted");
    let planted = dir.join("planted");
    fs::write(&planted, b"theirs").unwrap();
    assert!(create(&planted, b"ours").is_err());
    assert_eq!(fs::read(&planted).unwrap(), b"theirs");
    #[cfg(unix)]
    {
        let link = dir.join("link");
        std::os::unix::fs::symlink(&planted, &link).unwrap();
        assert!(create(&link, b"ours").is_err());
        assert_eq!(fs::read(&planted).unwrap(), b"theirs");
        assert!(fs::symlink_metadata(&link).is_ok());
    }
}

/// Past the bytes that may lie unread none is written; one read makes room.
#[test]
fn unread_files_are_bounded() {
    let (dir, files) = (dir("bounded"), files());
    let first = files.write(&dir, b"abc").unwrap();
    files.listed().files[0].bytes = MAX_UNREAD - 1;
    assert!(files.write(&dir, b"abc").is_err());
    assert_eq!(count(&dir), 1);
    files.sent(&first);
    fs::remove_file(first).unwrap();
    assert!(!files.overdue(OVERDUE));
    files.write(&dir, b"abc").unwrap();
}

/// A picture of 100 × 2 cells, two tiles, in a terminal drawing pixels.
struct Scene {
    backend: TestBackend,
    frame: Buffer,
    uploads: Uploads,
}

fn scene(files: &'static Files) -> Scene {
    let data = ImageData::new(800, 32, vec![255; 800 * 32 * 4]).unwrap();
    let surface = Surface::new(0, data, [0.0, 0.0, 100.0, 2.0], (100, 2));
    let mut frame = Buffer::empty(Rect::new(0, 0, 100, 2));
    for x in [0, 99] {
        frame
            .cell_mut(x, 0)
            .unwrap()
            .set_image(super::super::CellImage {
                surface: surface.clone(),
                column: x,
                row: 0,
                beneath: crate::style::Color::Reset,
                beneath_painted: false,
                opaque: true,
                glyph: " ",
                fg: crate::style::Color::Reset,
                bg: crate::style::Color::Reset,
            });
    }
    let mut backend = TestBackend::new(100, 2);
    backend.set_image_support(ImageSupport::KittyPlaceholders);
    Scene {
        backend,
        frame,
        uploads: Uploads::listed_in(files),
    }
}

impl Scene {
    /// Send what the frame shows, all of it anew, and return the bytes.
    fn send(&mut self) -> String {
        self.uploads.free_all(&mut self.backend).unwrap();
        self.backend.clear_bytes();
        self.uploads.send(&self.frame, &mut self.backend).unwrap();
        String::from_utf8(self.backend.bytes().to_vec()).unwrap()
    }

    /// Offer files in `dirs`; the ids of the queries.
    fn offer(&mut self, dirs: &[PathBuf]) -> Vec<u32> {
        let asked = String::from_utf8(self.uploads.offer(dirs)).unwrap();
        let ids = asked.split("i=").skip(1);
        ids.map(|s| s.split(';').next().unwrap().parse().unwrap())
            .collect()
    }
}

/// Files are used once the terminal has said that it reads them, in the
/// place it said so of; a tile's pixels are in one, without alpha.
#[test]
fn an_accepted_offer_turns_files_on() {
    let (refused, taken, files) = (dir("refused"), dir("taken"), files());
    let mut s = scene(files);
    let ids = s.offer(&[refused.clone(), taken.clone()]);
    assert_eq!((count(&refused), count(&taken)), (1, 1));
    assert!(!s.send().contains("t=t"), "nothing answered yet");

    s.uploads.answered(ids[0], false);
    s.uploads.answered(ids[0] ^ 1 << 20, true);
    assert!(!s.send().contains("t=t"), "refused, and no answer of ours");

    s.uploads.answered(ids[1], true);
    assert_eq!((count(&refused), count(&taken)), (0, 0), "offers are gone");
    let sent = s.send();
    assert_eq!(sent.matches("t=t,f=24,s=").count(), 2, "{sent}");
    assert_eq!((count(&refused), count(&taken)), (0, 2));
    let largest = fs::read_dir(&taken).unwrap();
    let largest = largest.map(|f| f.unwrap().metadata().unwrap().len()).max();
    assert_eq!(largest, Some(97 * 8 * 32 * 3), "96 columns and one shared");
    assert!(sent.len() < 2000, "no pixels in the escapes");
    // A second answer changes nothing.
    s.uploads.answered(ids[1], false);
    assert!(s.send().contains("t=t"));
    files.remove_all();
}

/// Where a file cannot be made — its directory went — pixels go inline.
#[test]
fn without_a_file_pixels_go_inline() {
    let (dir, files) = (dir("gone"), files());
    let mut s = scene(files);
    let ids = s.offer(std::slice::from_ref(&dir));
    s.uploads.answered(ids[0], true);
    fs::remove_dir_all(&dir).unwrap();
    let sent = s.send();
    assert!(!sent.contains("t=t") && sent.contains("a=t,f=24"));
    assert!(files.listed().files.is_empty());
}

/// A terminal that stops reading files is sent everything again, inline;
/// one that reads them never is.
#[test]
fn files_left_unread_turn_them_off() {
    let (dir, files) = (dir("unread"), files());
    let mut s = scene(files);
    let ids = s.offer(std::slice::from_ref(&dir));
    s.uploads.answered(ids[0], true);
    s.send();
    assert!(!s.uploads.give_up_files(OVERDUE), "it has time");
    for file in fs::read_dir(&dir).unwrap() {
        fs::remove_file(file.unwrap().path()).unwrap();
    }
    assert!(!s.uploads.give_up_files(Duration::ZERO), "all were read");
    s.send();
    assert!(s.uploads.give_up_files(Duration::ZERO));
    assert_eq!(count(&dir), 0);
    assert!(!s.send().contains("t=t"));
}

/// A tile's thread that writes a file as the app leaves: the file is waited
/// for and deleted, and it writes no other.
#[test]
fn leaving_beats_the_threads() {
    let (dir, files) = (dir("threads"), files());
    let into = dir.clone();
    let writer = std::thread::spawn(move || while files.write(&into, &[7; 1 << 20]).is_ok() {});
    while count(&dir) < 3 {
        std::thread::yield_now();
    }
    files.remove_all();
    assert_eq!(count(&dir), 0);
    writer.join().unwrap();
    assert_eq!(count(&dir), 0);
    files.open();
    assert!(files.write(&dir, b"abc").is_ok(), "back in the terminal");
}

/// One made and not yet told of is not late, however long the app is busy.
#[test]
fn a_file_has_its_time_from_when_it_is_sent() {
    let (dir, files) = (dir("told"), files());
    let path = files.write(&dir, b"abc").unwrap();
    assert!(!files.overdue(Duration::ZERO));
    files.sent(&path);
    assert!(files.overdue(Duration::ZERO));
    files.remove_all();
}

/// Leaving TUI mode, which the panic hook, a suspend and SIGTERM do too,
/// deletes what was not read.
#[test]
fn leaving_deletes_the_files() {
    let dir = dir("leaving");
    // Another test may be leaving.
    while FILES.write(&dir, b"abc").is_err() {
        FILES.open();
    }
    let left = crate::render::backend_crossterm::restore_terminal(&mut Vec::new(), || Ok(()));
    // On Windows mouse capture needs a console (`uploads`' tests).
    if cfg!(not(windows)) {
        left.unwrap();
    }
    assert_eq!(count(&dir), 0);
}

/// An app after another in one program is offered files too.
#[test]
fn an_offer_follows_leaving() {
    let (dir, files) = (dir("again"), files());
    files.remove_all();
    assert_eq!(scene(files).offer(std::slice::from_ref(&dir)).len(), 1);
    files.remove_all();
}
