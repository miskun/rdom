use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use super::source::{Source, parse, read_data};
use super::worker::Workers;
use super::*;

fn path(src: &str) -> Option<PathBuf> {
    match parse(src) {
        Ok(Source::Path(p)) => Some(p),
        _ => None,
    }
}

/// A `src` with no scheme is a path as written; one letter is a drive.
#[test]
fn a_src_without_a_scheme_is_a_path() {
    for src in [
        "a.png",
        "a b%20.png",
        "./a:b.png",
        "/x/a.png",
        r"C:\a.png",
        "50%",
    ] {
        assert_eq!(path(src), Some(PathBuf::from(src)), "{src}");
    }
    assert_eq!(path("\n a.png "), Some(PathBuf::from("a.png")));
    assert_eq!(parse(" "), Err(ImageLoadError::EmptySource));
    assert_eq!(
        parse("My+App-1.0:x"),
        Ok(Source::Other {
            scheme: "my+app-1.0".into()
        })
    );
    assert_eq!(parse("DATA:,x"), Ok(Source::Data(",x")));
}

/// RFC 8089: this machine's files, percent-decoded, without query or
/// fragment.
#[cfg(unix)]
#[test]
fn a_file_url_is_a_local_path() {
    for src in [
        "file:///a%20b.png",
        "FILE://localhost/a%20b.png?v=2",
        "file:/a%20b.png#x",
    ] {
        assert_eq!(path(src), Some(PathBuf::from("/a b.png")), "{src}");
    }
    for src in ["file://server/a.png", "file:a.png", "file://", "file:"] {
        assert!(
            matches!(parse(src), Err(ImageLoadError::BadUrl(_))),
            "{src}"
        );
    }
}

/// Opening a share would send the user's credentials to its server.
#[cfg(windows)]
#[test]
fn a_path_to_another_machine_is_refused() {
    assert_eq!(path("file:///C:/a.png"), Some(PathBuf::from("C:/a.png")));
    for src in [
        r"\\server\share\a.png",
        "//server/share/a.png",
        r"\\.\pipe\p",
        "CON",
    ] {
        let got = source::read_file(None, std::path::Path::new(src));
        assert_eq!(got, Err(ImageLoadError::NotAFile), "{src}");
    }
}

/// WHATWG Fetch §6 and Infra §7: percent-encoded, or base64 whose white
/// space and padding do not matter.
#[test]
fn data_urls() {
    let ok = |url: &str| read_data(url).unwrap();
    assert_eq!(ok("image/png,a%20%2Cb%zz"), b"a ,b%zz");
    assert_eq!(ok("image/png;base64,aGk="), b"hi");
    assert_eq!(ok(";x=y; BASE64 ,a G\nk"), b"hi");
    assert_eq!(ok(";base64,aGk%3D#frag"), b"hi");
    assert_eq!(ok(";base64,+/+/"), [0xFB, 0xFF, 0xBF]);
    assert_eq!(ok(";base64,"), b"");
    assert_eq!(ok(";base64,YWJj"), b"abc");
    for url in ["image/png", ";base64,a", ";base64,a===", ";base64,a*bc"] {
        assert!(
            matches!(read_data(url), Err(ImageLoadError::BadUrl(_))),
            "{url}"
        );
    }
}

/// A photo is turned as its Exif orientation says: this one lies on its
/// side.
#[cfg(feature = "image-decoding")]
#[test]
fn a_photo_is_turned_by_its_orientation() {
    let mut jpeg = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(32, 16)
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
    let jpeg = jpeg.into_inner();
    let size = |bytes: &[u8]| {
        let d = decode::decode(bytes).unwrap();
        (d.width(), d.height())
    };
    assert_eq!(size(&jpeg), (32, 16));
    // An APP1 segment with one tag, 0x0112 Orientation = 6 (rotate 90°).
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
    exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0]);
    let mut turned = jpeg[..2].to_vec();
    turned.extend([0xFF, 0xE1]);
    turned.extend((exif.len() as u16 + 2).to_be_bytes());
    turned.extend(exif);
    turned.extend(&jpeg[2..]);
    assert_eq!(size(&turned), (16, 32));
}

/// A job not started can be dropped; one that runs is still taken. No more
/// than four run at a time.
#[test]
fn the_queue_drops_jobs_not_started() {
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let (started, starts) = mpsc::channel::<String>();
    let from = ImageSources {
        base: None,
        loader: Some(Arc::new(move |src: &str| {
            started.send(src.to_string()).unwrap();
            gate.lock().unwrap().recv().unwrap();
            Err("done".to_string())
        })),
    };
    let mut workers = Workers::default();
    let app = crate::runtime::app::handle::AppShared::new();
    for id in 0..6 {
        workers.submit(id, format!("ex:{id}"), from.clone(), &app);
    }
    let mut running: Vec<String> = (0..4)
        .map(|_| {
            starts
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        })
        .collect();
    running.sort();
    assert_eq!(running, ["ex:0", "ex:1", "ex:2", "ex:3"]);
    assert!(starts.try_recv().is_err());
    assert!(workers.cancel(4));
    assert!(!workers.cancel(0));
    // Waiting for none takes what is there.
    assert!(workers.take(&[]).is_empty());
    (0..5).for_each(|_| go.send(()).unwrap());
    let ids: Vec<u64> = workers
        .take(&[0, 1, 2, 3, 5])
        .iter()
        .map(|d| d.id)
        .collect();
    assert_eq!(ids, [0, 1, 2, 3, 5]);
}
