//! `<img src>` (IMAGES phase 4; HTML §4.8.4.3): what loads, when it shows,
//! `load` / `error`, and what a hostile source cannot do.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use crate::css_phase15::{by_id, doc, row, sheet};
use rdom_core::{ListenerOptions, NodeId};
use rdom_tui::render::{Terminal, TestBackend};
use rdom_tui::runtime::builtins::image::{clear_image, image, set_image, status};
use rdom_tui::{App, ImageData, ImageLoadError, ImageStatus, TuiDom};

const CSS: &str = "p { margin: 0 }";

/// A 16 × 16 picture (2 × 1 cells) of one color.
fn swatch(rgb: [u8; 3]) -> ImageData {
    let [r, g, b] = rgb;
    ImageData::new(16, 16, [r, g, b, 255].repeat(256)).unwrap()
}

fn encoded(format: image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(16, 16, image::Rgb([200, 0, 0]))
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

/// A fresh directory for `test`'s files, inside `target`.
fn dir(test: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("image_src-{}", std::process::id()))
        .join(test);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// On the wall clock: loads happen in the background.
fn live(dom: TuiDom) -> App<TestBackend> {
    let terminal = Terminal::new(TestBackend::new(20, 3)).unwrap();
    App::with_backend(dom, sheet(CSS), terminal).unwrap()
}

/// On a virtual clock: a frame waits for the pictures it asked for.
fn headless(dom: TuiDom) -> App<TestBackend> {
    live(dom).with_virtual_clock()
}

fn drawn(mut app: App<TestBackend>) -> App<TestBackend> {
    app.draw_if_dirty().unwrap();
    app
}

fn top(app: &App<TestBackend>) -> String {
    row(app.terminal().buffer(), 0).trim_end().to_string()
}

/// `src`'s status after a frame.
fn loaded(src: &str) -> ImageStatus {
    let mut dom = doc(r#"<p><img id="i"></p>"#);
    let i = by_id(&dom, "i");
    dom.set_attribute(i, "src", src).unwrap();
    status(drawn(headless(dom)).dom(), i)
}

fn failure(src: &str) -> ImageLoadError {
    match loaded(src) {
        ImageStatus::Failed(why) => why,
        other => panic!("{src}: {other:?}"),
    }
}

/// Every `load` and `error` at `img`, and whether one reached its parent.
fn log(dom: &mut TuiDom, img: NodeId) -> Rc<RefCell<Vec<&'static str>>> {
    let log = Rc::new(RefCell::new(Vec::new()));
    for (node, load, error) in [
        (img, "load", "error"),
        (dom.root(), "load bubbled", "error bubbled"),
    ] {
        for (name, said) in [("load", load), ("error", error)] {
            let log = log.clone();
            dom.add_event_listener(node, name, ListenerOptions::default(), move |_| {
                log.borrow_mut().push(said)
            })
            .unwrap();
        }
    }
    log
}

/// Draw frames until `done`, as the live loop does.
fn draw_until(app: &mut App<TestBackend>, done: impl Fn(&App<TestBackend>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done(app) {
        assert!(Instant::now() < deadline, "it never came");
        std::thread::sleep(Duration::from_millis(2));
        app.draw_if_dirty().unwrap();
    }
}

// ── Where a picture comes from ──────────────────────────────────────

/// The four formats, told by their bytes: the files' names lie.
#[test]
fn a_file_of_each_format_loads() {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let dir = dir("formats");
    for format in [Png, Jpeg, WebP, Gif] {
        let path = dir.join(format!("{format:?}.txt"));
        std::fs::write(&path, encoded(format)).unwrap();
        let mut dom = doc(r#"<p><img id="i" alt="no"></p>"#);
        let i = by_id(&dom, "i");
        dom.set_attribute(i, "src", path.to_str().unwrap()).unwrap();
        let app = drawn(headless(dom));
        assert_eq!(status(app.dom(), i), ImageStatus::Ready, "{format:?}");
        assert_eq!(top(&app), "▀▀", "{format:?}");
        let px = &image(app.dom(), i).unwrap().rgba()[..4];
        assert!(
            px[0] > 190 && px[1] < 12 && px[3] == 255,
            "{format:?}: {px:?}"
        );
    }
}

/// A relative path starts at the base the app set and is taken as written;
/// a `file:` URL is percent-encoded.
#[test]
fn a_relative_path_starts_at_the_base() {
    let dir = dir("base dir");
    std::fs::write(dir.join("100% a.png"), encoded(image::ImageFormat::Png)).unwrap();
    let mut dom = doc(r#"<p><img id="i" src=" 100% a.png "></p>"#);
    let i = by_id(&dom, "i");
    let file = dir.join("100% a.png");
    let app = drawn(headless(dom).with_image_base(&dir));
    assert_eq!(status(app.dom(), i), ImageStatus::Ready);

    dom = doc(r#"<p><img id="i"></p>"#);
    let i = by_id(&dom, "i");
    let path = file.to_str().unwrap().replace('\\', "/");
    let slash = if path.starts_with('/') { "" } else { "/" };
    let url = format!(
        "file://{slash}{}",
        path.replace('%', "%25").replace(' ', "%20")
    );
    dom.set_attribute(i, "src", &url).unwrap();
    assert_eq!(status(drawn(headless(dom)).dom(), i), ImageStatus::Ready);
}

/// Any other scheme is the app's, as bytes or pixels; without a loader it
/// is an error.
#[test]
fn other_schemes_are_the_apps() {
    let mut dom = doc(
        r#"<p><img id="a" src="mem:px"><img id="b" src="mem:png"><img id="c" src="mem:no"></p>"#,
    );
    let ids = ["a", "b", "c"].map(|id| by_id(&dom, id));
    dom.set_attribute(ids[0], "alt", "A").unwrap();
    let app = drawn(headless(dom).with_image_loader(|src: &str| match src {
        "mem:px" => Ok(swatch([0, 0, 255]).into()),
        "mem:png" => Ok(encoded(image::ImageFormat::Png).into()),
        _ => Err("no such picture".to_string()),
    }));
    assert_eq!(status(app.dom(), ids[0]), ImageStatus::Ready);
    assert_eq!(status(app.dom(), ids[1]), ImageStatus::Ready);
    assert_eq!(
        status(app.dom(), ids[2]),
        ImageStatus::Failed(ImageLoadError::Loader("no such picture".into()))
    );
    assert_eq!(
        failure("HTTPS://example.com/a.png"),
        ImageLoadError::NoLoader {
            scheme: "https".into()
        }
    );
}

// ── When it shows ───────────────────────────────────────────────────

/// The UI thread never waits: `alt` shows meanwhile, then the picture.
#[test]
fn alt_shows_while_it_loads() {
    let mut dom = doc(r#"<p><img id="i" src="slow:" alt="wait"></p>"#);
    let i = by_id(&dom, "i");
    let events = log(&mut dom, i);
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let mut app = drawn(live(dom).with_image_loader(move |_: &str| {
        gate.lock().unwrap().recv().unwrap();
        Ok(swatch([255, 0, 0]).into())
    }));
    assert_eq!(status(app.dom(), i), ImageStatus::Loading);
    assert_eq!(top(&app), "wait");
    assert!(events.borrow().is_empty());
    go.send(()).unwrap();
    draw_until(&mut app, |app| status(app.dom(), i) != ImageStatus::Loading);
    assert_eq!(top(&app), "▀▀");
    assert_eq!(*events.borrow(), ["load"]);
}

/// HTML §4.8.4.3: the picture shown stays until the next is ready, and
/// goes when the next fails.
#[test]
fn a_new_src_replaces_the_picture_when_it_is_ready() {
    let mut dom = doc(r#"<p><img id="i" src="ex:one" alt="alt"></p>"#);
    let i = by_id(&dom, "i");
    let events = log(&mut dom, i);
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let mut app = drawn(live(dom).with_image_loader(move |src: &str| {
        gate.lock().unwrap().recv().unwrap();
        match src {
            "ex:one" => Ok(swatch([255, 0, 0]).into()),
            _ => Err("gone".into()),
        }
    }));
    go.send(()).unwrap();
    draw_until(&mut app, |app| top(app) == "▀▀");
    app.dom_mut().set_attribute(i, "src", "ex:two").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(status(app.dom(), i), ImageStatus::Loading);
    assert_eq!(top(&app), "▀▀");
    go.send(()).unwrap();
    draw_until(&mut app, |app| status(app.dom(), i) != ImageStatus::Loading);
    assert_eq!(top(&app), "alt");
    assert_eq!(*events.borrow(), ["load", "error"]);
}

/// The result of a `src` replaced meanwhile is dropped, whenever it comes.
#[test]
fn the_result_of_an_earlier_src_is_dropped() {
    let mut dom = doc(r#"<p><img id="i" src="ex:slow"></p>"#);
    let i = by_id(&dom, "i");
    let events = log(&mut dom, i);
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let (started, starts) = mpsc::channel::<()>();
    let finished = Arc::new(AtomicUsize::new(0));
    let count = finished.clone();
    let mut app = drawn(live(dom).with_image_loader(move |src: &str| {
        let data = if src == "ex:slow" {
            started.send(()).unwrap();
            gate.lock().unwrap().recv().unwrap();
            swatch([255, 0, 0])
        } else {
            swatch([0, 0, 255])
        };
        count.fetch_add(1, Ordering::SeqCst);
        Ok(data.into())
    }));
    // One no thread has started is not loaded at all.
    starts.recv_timeout(Duration::from_secs(5)).unwrap();
    app.dom_mut().set_attribute(i, "src", "ex:quick").unwrap();
    draw_until(&mut app, |app| status(app.dom(), i) == ImageStatus::Ready);
    go.send(()).unwrap();
    draw_until(&mut app, |_| finished.load(Ordering::SeqCst) == 2);
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(2));
        app.draw_if_dirty().unwrap();
    }
    assert_eq!(image(app.dom(), i).unwrap().rgba()[..3], [0, 0, 255]);
    assert_eq!(*events.borrow(), ["load"]);
}

/// So is one that comes while the new source still loads.
#[test]
fn an_earlier_result_does_not_pass_for_the_new_one() {
    let mut dom = doc(r#"<p><img id="i" src="ex:first"></p>"#);
    let i = by_id(&dom, "i");
    let events = log(&mut dom, i);
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let (started, starts) = mpsc::channel::<()>();
    let mut app = drawn(live(dom).with_image_loader(move |src: &str| {
        if src == "ex:first" {
            started.send(()).unwrap();
            return Ok(swatch([255, 0, 0]).into());
        }
        gate.lock().unwrap().recv().unwrap();
        Ok(swatch([0, 0, 255]).into())
    }));
    // No frame runs between the first one's end and the new `src`.
    starts.recv_timeout(Duration::from_secs(5)).unwrap();
    app.dom_mut().set_attribute(i, "src", "ex:second").unwrap();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(2));
        app.draw_if_dirty().unwrap();
    }
    assert_eq!(status(app.dom(), i), ImageStatus::Loading);
    assert!(events.borrow().is_empty());
    go.send(()).unwrap();
    draw_until(&mut app, |app| status(app.dom(), i) == ImageStatus::Ready);
    assert_eq!(image(app.dom(), i).unwrap().rgba()[..3], [0, 0, 255]);
}

/// Two `<img>`s asking for one source together load it once, and share the
/// pixels.
#[test]
fn one_load_serves_every_image_that_asks_for_it() {
    let dom = doc(r#"<p><img id="a" src="ex:1"><img id="b" src="ex:1"></p>"#);
    let (a, b) = (by_id(&dom, "a"), by_id(&dom, "b"));
    let loads = Arc::new(AtomicUsize::new(0));
    let count = loads.clone();
    let mut app = drawn(headless(dom).with_image_loader(move |_: &str| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(swatch([255, 0, 0]).into())
    }));
    let bytes = |app: &App<TestBackend>, id| image(app.dom(), id).unwrap().rgba().as_ptr();
    assert_eq!(bytes(&app, a), bytes(&app, b));
    assert_eq!(loads.load(Ordering::SeqCst), 1);
    // Set again, to the same value, it loads again: the file may have
    // changed.
    app.dom_mut().set_attribute(a, "src", "ex:1").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(loads.load(Ordering::SeqCst), 2);
}

/// An element made and filled before it is inserted, one inserted with its
/// `src` in markup, and one moved: each loads once.
#[test]
fn inserted_images_load_once() {
    let mut dom = doc(r#"<p id="p"></p><div id="d"><img id="i" src="ex:in"></div>"#);
    let (p, i) = (by_id(&dom, "p"), by_id(&dom, "i"));
    let loads = Arc::new(AtomicUsize::new(0));
    let count = loads.clone();
    let made = dom.create_element("img");
    let mut app = headless(dom).with_image_loader(move |_: &str| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(swatch([255, 0, 0]).into())
    });
    app.dom_mut().set_attribute(made, "src", "ex:made").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(
        status(app.dom(), made),
        ImageStatus::Ready,
        "not in the tree"
    );
    app.dom_mut().append_child(p, made).unwrap();
    app.dom_mut().append_child(p, i).unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(top(&app), "▀▀▀▀");
    assert_eq!(loads.load(Ordering::SeqCst), 2);
}

/// An element removed and dropped while its picture loads gets nothing.
#[test]
fn an_image_removed_while_it_loads() {
    let mut dom = doc(r#"<p id="p"><img id="i" src="ex:"></p>"#);
    let (p, i) = (by_id(&dom, "p"), by_id(&dom, "i"));
    let events = log(&mut dom, i);
    let (go, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let mut app = drawn(live(dom).with_image_loader(move |_: &str| {
        gate.lock().unwrap().recv().unwrap();
        Ok(swatch([255, 0, 0]).into())
    }));
    app.dom_mut().remove_child(p, i).unwrap();
    app.dom_mut().drop_subtree(i).unwrap();
    // Another takes its place in the arena: the picture is not its.
    let other = app.dom_mut().create_element("img");
    app.dom_mut().append_child(p, other).unwrap();
    go.send(()).unwrap();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(2));
        app.draw_if_dirty().unwrap();
    }
    assert!(events.borrow().is_empty());
    assert_eq!(status(app.dom(), other), ImageStatus::Empty);
}

/// A clone loads its `src` when the picture it copied is not that one's
/// (HTML §4.8.3's cloning steps), and does not when it is.
#[test]
fn a_clone_loads_what_its_src_names() {
    let mut dom = doc(r#"<p id="p"><img id="i" src="ex:a"></p>"#);
    let (p, i) = (by_id(&dom, "p"), by_id(&dom, "i"));
    let events = log(&mut dom, i);
    let loads = Arc::new(Mutex::new(Vec::new()));
    let (go, gate) = mpsc::channel::<()>();
    let (seen, gate) = (loads.clone(), Mutex::new(gate));
    let mut app = drawn(live(dom).with_image_loader(move |src: &str| {
        seen.lock().unwrap().push(src.to_string());
        if src == "ex:b" {
            gate.lock().unwrap().recv().unwrap();
            return Ok(swatch([0, 0, 255]).into());
        }
        Ok(swatch([255, 0, 0]).into())
    }));
    draw_until(&mut app, |_| events.borrow().len() == 1);
    let same = app.dom_mut().clone_node(i, true);
    app.dom_mut().append_child(p, same).unwrap();
    app.dom_mut().set_attribute(i, "src", "ex:b").unwrap();
    app.draw_if_dirty().unwrap();
    let copy = app.dom_mut().clone_node(i, true);
    app.dom_mut().append_child(p, copy).unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(status(app.dom(), same), ImageStatus::Ready);
    assert_eq!(status(app.dom(), copy), ImageStatus::Loading);
    (0..2).for_each(|_| go.send(()).unwrap());
    draw_until(&mut app, |app| {
        status(app.dom(), copy) == ImageStatus::Ready
    });
    assert_eq!(image(app.dom(), copy).unwrap().rgba()[..3], [0, 0, 255]);
    assert_eq!(*loads.lock().unwrap(), ["ex:a", "ex:b", "ex:b"]);
}

// ── The last writer wins ────────────────────────────────────────────

#[test]
fn set_image_and_src_the_last_one_wins() {
    let dom = doc(r#"<p><img id="i" src="ex:src" alt="alt"></p>"#);
    let i = by_id(&dom, "i");
    let first = |app: &App<TestBackend>| image(app.dom(), i).map(|d| d.rgba()[..3].to_vec());
    let mut app = headless(dom).with_image_loader(|_: &str| Ok(swatch([255, 0, 0]).into()));
    // Over a `src` not yet read.
    set_image(app.dom_mut(), i, swatch([0, 0, 255]));
    app.draw_if_dirty().unwrap();
    assert_eq!(first(&app), Some(vec![0, 0, 255]));
    // A `src` set after it.
    app.dom_mut().set_attribute(i, "src", "ex:src").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(first(&app), Some(vec![255, 0, 0]));
    // Cleared, it stays so, also when the element is moved.
    app.dom_mut().set_attribute(i, "src", "ex:src").unwrap();
    clear_image(app.dom_mut(), i);
    let p = app.dom().node(i).parent_node().unwrap().id();
    app.dom_mut().append_child(p, i).unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(first(&app), None);
    assert_eq!(status(app.dom(), i), ImageStatus::Empty);
    assert_eq!(top(&app), "alt");
}

/// Also between writes made before there is an `App`.
#[test]
fn the_last_writer_wins_before_the_app_too() {
    let red = |dom: TuiDom| {
        drawn(headless(dom).with_image_loader(|_: &str| Ok(swatch([255, 0, 0]).into())))
    };
    let first = |app: &App<TestBackend>, i| image(app.dom(), i).map(|d| d.rgba()[0]);
    let page = |src: &str| {
        let dom = doc(&format!(r#"<p><img id="i" {src}></p>"#));
        let i = by_id(&dom, "i");
        (dom, i)
    };

    let (mut dom, i) = page("");
    set_image(&mut dom, i, swatch([0, 0, 255]));
    dom.set_attribute(i, "src", "ex:").unwrap();
    assert_eq!(first(&red(dom), i), Some(255), "src after set_image");

    let (mut dom, i) = page(r#"src="ex:""#);
    clear_image(&mut dom, i);
    assert_eq!(first(&red(dom), i), None, "clear_image after src");

    let (mut dom, i) = page(r#"src="ex:""#);
    set_image(&mut dom, i, swatch([0, 0, 255]));
    let mut app = red(dom);
    assert_eq!(first(&app, i), Some(0), "set_image after src");
    app.dom_mut().remove_attribute(i, "src").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(first(&app, i), Some(0), "the app's own pixels stay");
}

/// Removing a `src` that has not loaded leaves the app's pixels, whether or
/// not a frame has read it.
#[test]
fn removing_a_src_still_loading_keeps_the_apps_pixels() {
    for read in [false, true] {
        let mut dom = doc(r#"<p><img id="i"></p>"#);
        let i = by_id(&dom, "i");
        set_image(&mut dom, i, swatch([0, 0, 255]));
        let (go, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let mut app = drawn(live(dom).with_image_loader(move |_: &str| {
            let _ = gate.lock().unwrap().recv();
            Err("late".into())
        }));
        app.dom_mut().set_attribute(i, "src", "ex:").unwrap();
        assert_eq!(status(app.dom(), i), ImageStatus::Loading, "at once");
        if read {
            app.draw_if_dirty().unwrap();
            assert!(app.images_loading());
        }
        app.dom_mut().remove_attribute(i, "src").unwrap();
        app.draw_if_dirty().unwrap();
        assert_eq!(status(app.dom(), i), ImageStatus::Ready, "{read}");
        // The loader is still stuck, and nothing waits for it.
        assert!(!app.images_loading());
        drop(go);
    }
}

/// Removing `src` takes the picture it loaded off; one the app set stays.
#[test]
fn removing_src() {
    let dom = doc(r#"<p><img id="i" src="ex:" alt="alt"></p>"#);
    let i = by_id(&dom, "i");
    let mut app = drawn(headless(dom).with_image_loader(|_: &str| Ok(swatch([255, 0, 0]).into())));
    assert_eq!(top(&app), "▀▀");
    app.dom_mut().remove_attribute(i, "src").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(top(&app), "alt");
    assert_eq!(status(app.dom(), i), ImageStatus::Empty);

    app.dom_mut().set_attribute(i, "src", "ex:").unwrap();
    set_image(app.dom_mut(), i, swatch([0, 0, 255]));
    app.dom_mut().remove_attribute(i, "src").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(top(&app), "▀▀");
}

/// The usual fallback: an `error` listener sets another `src`.
#[test]
fn an_error_listener_can_name_another_source() {
    let mut dom = doc(r#"<p><img id="i" src="ex:missing"></p>"#);
    let i = by_id(&dom, "i");
    let events = log(&mut dom, i);
    dom.add_event_listener(i, "error", ListenerOptions::default(), move |ctx| {
        ctx.dom.set_attribute(i, "src", "ex:spare").unwrap();
    })
    .unwrap();
    let app = drawn(headless(dom).with_image_loader(|src: &str| match src {
        "ex:spare" => Ok(swatch([255, 0, 0]).into()),
        _ => Err("missing".into()),
    }));
    // The frame that waited for the first one waited for this one too.
    assert_eq!(top(&app), "▀▀");
    assert_eq!(*events.borrow(), ["error", "load"]);
}

// ── What a source cannot do ─────────────────────────────────────────

/// Not there, a directory, not a picture, a corrupt one: each says so and
/// shows `alt`.
#[test]
fn a_source_that_is_no_picture_fails() {
    let dir = dir("bad");
    let at = |name: &str| dir.join(name).to_str().unwrap().to_string();
    assert_eq!(failure(""), ImageLoadError::EmptySource);
    assert!(matches!(failure(&at("none.png")), ImageLoadError::Read(_)));
    assert_eq!(failure(dir.to_str().unwrap()), ImageLoadError::NotAFile);
    std::fs::write(at("text.png"), "hello").unwrap();
    assert_eq!(failure(&at("text.png")), ImageLoadError::UnknownFormat);
    let png = encoded(image::ImageFormat::Png);
    std::fs::write(at("cut.png"), &png[..png.len() / 2]).unwrap();
    assert!(matches!(failure(&at("cut.png")), ImageLoadError::Decode(_)));
}

/// A FIFO nobody writes to would block its reader, and a device may never
/// end.
#[cfg(unix)]
#[test]
fn a_pipe_or_a_device_is_refused() {
    let pipe = dir("pipe").join("p.png");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    assert_eq!(failure(pipe.to_str().unwrap()), ImageLoadError::NotAFile);
    assert_eq!(failure("/dev/zero"), ImageLoadError::NotAFile);
}

/// A header's claim is checked before anything of its size is allocated.
#[test]
fn a_header_claiming_a_huge_picture_is_refused() {
    let dir = dir("huge");
    let path = dir.join("bomb.png");
    // The signature and an IHDR of 65535 × 65535, 8-bit RGBA.
    let mut ihdr = b"IHDR".to_vec();
    ihdr.extend(65535u32.to_be_bytes());
    ihdr.extend(65535u32.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(13u32.to_be_bytes());
    png.extend(&ihdr);
    png.extend(crc32(&ihdr).to_be_bytes());
    png.extend(8u32.to_be_bytes());
    png.extend(b"IDAT");
    std::fs::write(&path, png).unwrap();
    assert_eq!(
        failure(path.to_str().unwrap()),
        ImageLoadError::TooManyPixels {
            width: 65535,
            height: 65535
        }
    );
}

/// A RIFF chunk's name and size say what they like: a WebP of a few dozen
/// bytes must not make its decoder ask for the 4 GiB they claim.
#[test]
fn a_webp_whose_chunks_lie_is_refused() {
    let dir = dir("webp");
    let chunk =
        |name: &[u8; 4], size: u32, body: &[u8]| [&name[..], &size.to_le_bytes(), body].concat();
    let webp = |chunks: &[Vec<u8>]| {
        let body = [&b"WEBP"[..], &chunks.concat()].concat();
        chunk(b"RIFF", body.len() as u32, &body)
    };
    // A 1 × 1 canvas with Exif metadata.
    let canvas = chunk(b"VP8X", 10, &[0x08, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let exif = webp(&[
        canvas.clone(),
        chunk(b"VP8L", 0, &[]),
        chunk(b"EXIF", 0xFFFF_FFFE, &[]),
    ]);
    // A frame of 16383 × 16383 on it.
    let frame = chunk(
        b"VP8 ",
        10,
        &[0, 0, 0, 0x9d, 0x01, 0x2a, 0xFF, 0x3F, 0xFF, 0x3F],
    );
    let vast = webp(&[canvas, frame]);
    for (name, bytes) in [("exif", exif), ("frame", vast)] {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        let why = failure(path.to_str().unwrap());
        match name {
            "exif" => assert!(
                matches!(&why, ImageLoadError::Decode(w) if w.contains("past its end")),
                "{why:?}"
            ),
            _ => assert_eq!(
                why,
                ImageLoadError::TooManyPixels {
                    width: 16383,
                    height: 16383
                }
            ),
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| {
            if c & 1 == 1 {
                c >> 1 ^ 0xEDB8_8320
            } else {
                c >> 1
            }
        })
    })
}

/// A file past the size cap is not read whole (it is sparse: no disk).
#[test]
fn a_file_too_large_is_refused() {
    let path = dir("large").join("a.png");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len((64 << 20) + 1).unwrap();
    drop(file);
    let why = failure(path.to_str().unwrap());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(why, ImageLoadError::TooManyBytes { limit: 64 << 20 });
}

/// What a loader, a server or a file says cannot send the terminal an
/// escape sequence through the reason's text.
#[test]
fn a_reason_holds_no_control_characters() {
    let text = "a\u{1b}[2J\u{9b}2J\u{7}b".to_string();
    for why in [
        ImageLoadError::Loader(text.clone()),
        ImageLoadError::Read(text.clone()),
        ImageLoadError::Decode(text.clone()),
        ImageLoadError::BadUrl(text.clone()),
        ImageLoadError::NoLoader { scheme: text },
    ] {
        let said = why.to_string();
        assert!(!said.contains(char::is_control), "{said:?}");
        assert!(said.contains("[2J"), "{said:?}");
    }
}

/// A loader that panics is an error of its picture; the next one loads.
#[test]
fn a_loader_that_panics_fails_its_picture() {
    let dom = doc(r#"<p><img id="a" src="ex:boom"><img id="b" src="ex:ok"></p>"#);
    let (a, b) = (by_id(&dom, "a"), by_id(&dom, "b"));
    let mut app = drawn(headless(dom).with_image_loader(|src: &str| match src {
        "ex:boom" => panic!("boom"),
        _ => Ok(swatch([255, 0, 0]).into()),
    }));
    let ImageStatus::Failed(ImageLoadError::Loader(why)) = status(app.dom(), a) else {
        panic!("{:?}", status(app.dom(), a));
    };
    assert!(why.contains("boom"), "{why}");
    assert_eq!(status(app.dom(), b), ImageStatus::Ready);
    for _ in 0..8 {
        app.dom_mut().set_attribute(a, "src", "ex:boom").unwrap();
        app.draw_if_dirty().unwrap();
    }
    app.dom_mut().set_attribute(a, "src", "ex:ok").unwrap();
    app.draw_if_dirty().unwrap();
    assert_eq!(
        status(app.dom(), a),
        ImageStatus::Ready,
        "the threads live on"
    );
}

/// Its panic is caught, so the app's panic hook must stay out of it: it
/// would leave the alternate screen and print over the running app. A
/// process of its own, as a hook is the whole process's.
#[test]
fn a_caught_panic_does_not_touch_the_terminal() {
    const CHILD: &str = "RDOM_TEST_PANICKING_LOADER";
    if std::env::var_os(CHILD).is_some() {
        rdom_tui::runtime::app::panic_hook::install();
        let dom = doc(r#"<p><img src="ex:boom"></p>"#);
        drawn(headless(dom).with_image_loader(|_: &str| panic!("the loader's")));
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("image_src::a_caught_panic_does_not_touch_the_terminal")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
    assert!(
        !text.contains("the loader's") && !text.contains('\u{1b}'),
        "{text}"
    );
}

/// A recorded run waits for its pictures, so that a replay draws the same
/// frames.
#[test]
fn a_recording_waits_for_the_picture() {
    let dom = doc(r#"<p><img id="i" src="ex:slow"></p>"#);
    let i = by_id(&dom, "i");
    let app = drawn(
        live(dom)
            .with_recorder(rdom_tui::runtime::record::Recorder::new(std::io::sink()))
            .with_image_loader(|_: &str| {
                std::thread::sleep(Duration::from_millis(50));
                Ok(swatch([255, 0, 0]).into())
            }),
    );
    assert_eq!(status(app.dom(), i), ImageStatus::Ready);
}
