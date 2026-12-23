//! `<img>` — a replaced element showing pixels (IMAGES, `specs/IMAGES.md`).
//!
//! ## Contract (from HTML §4.8.3, adapted)
//!
//! - The pixels come from `src`, which an [`App`](crate::App) loads in the
//!   background, or from [`set_image`]; the last one written wins. Until
//!   they are there, when they fail to load ([`status`] says why), and at a
//!   color depth of 16 colors or fewer, the element shows its `alt` text
//!   as inline content.
//! - **`src`** is a path — relative ones from the working directory or
//!   [`App::with_image_base`](crate::App::with_image_base) — taken as
//!   written, a `file:` or a `data:` URL; any other scheme is the app's
//!   ([`App::with_image_loader`](crate::App::with_image_loader)). PNG,
//!   JPEG, WebP and GIF (its first frame) are told by their bytes. Only
//!   regular files up to 64 MiB are read, and pictures up to 64 Mi pixels
//!   decoded. `load` and `error` fire at the element and do not bubble.
//! - With pixels it is a replaced element: an inline-level box that takes
//!   its natural size where `width` / `height` are `auto`, keeps its
//!   natural ratio when one is given, and paints the pixels in its content
//!   box by `object-fit` / `object-position`.
//! - **Natural size.** Eight image pixels are a column and sixteen a row,
//!   the scale media queries use — on every terminal. The `width` and
//!   `height` attributes, in pixels or percent, are CSS sizes at that
//!   scale (presentational hints, as in HTML §15.4.3).
//! - **Real pixels** where the terminal draws them
//!   ([`ImageSupport`](crate::ImageSupport)) and nothing tints the cells;
//!   else **half blocks:** a cell shows two, one above the other
//!   (`▀`), each the average of the image under it, blended over the
//!   cell's background where the image is translucent. `opacity` and
//!   `filter` apply as to any content.

mod data;
pub(crate) mod load;

use std::cell::RefCell;
use std::rc::Rc;

use rdom_core::{Dom, NodeId};

use rdom_style::color::ColorDepth;

use crate::TuiDom;
use crate::ext::TuiExt;
use crate::render::pixels::Rendered;

#[cfg(test)]
pub(crate) use data::DECODED;
pub use data::{ImageData, ImageDataError};
pub(crate) use data::{Source, WeakImage};
pub use load::{ImageStatus, status};

/// An `<img>`'s or a `<canvas>`'s pixels and the last rendering of them.
#[derive(Debug)]
pub(crate) struct ImageSlot {
    pub(crate) data: ImageData,
    pub(crate) origin: Origin,
    pub(crate) rendered: RefCell<Option<Rendered>>,
}

/// Who set an `<img>`'s pixels, and when: a clone has them with no other
/// record of it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Origin {
    /// The app ([`set_image`]), not its `src`.
    pub(crate) by_app: bool,
    /// The element's `src` then. Another one now has not loaded.
    pub(crate) src: Option<Rc<str>>,
}

impl ImageSlot {
    pub(crate) fn new(data: ImageData) -> Rc<Self> {
        Self::from(data, Origin::default())
    }

    pub(crate) fn from(data: ImageData, origin: Origin) -> Rc<Self> {
        Rc::new(Self {
            data,
            origin,
            rendered: RefCell::new(None),
        })
    }

    /// The same pixels (shared), not rendered yet.
    pub(crate) fn fresh(&self) -> Rc<Self> {
        Self::from(self.data.clone(), self.origin.clone())
    }
}

impl PartialEq for ImageSlot {
    fn eq(&self, other: &Self) -> bool {
        self.data == other.data
    }
}

/// Show `data` in the `<img>` `img`, replacing what it showed — a `src`
/// set before, loaded or still loading, included. No `load` event fires.
/// Under an `App` the next frame lays it out and paints it. Does nothing
/// on any other element.
pub fn set_image(dom: &mut TuiDom, img: NodeId, data: ImageData) {
    if !is_img(dom, img) {
        return;
    }
    let src = load::app_wrote(dom, img);
    let origin = Origin { by_app: true, src };
    store(dom, img, Some(ImageSlot::from(data, origin)));
}

/// Take the pixels off the `<img>` `img`: it shows its `alt` text again. A
/// `src` still loading is dropped too; the next one set loads.
pub fn clear_image(dom: &mut TuiDom, img: NodeId) {
    if !is_img(dom, img) {
        return;
    }
    load::app_wrote(dom, img);
    if image(dom, img).is_some() {
        store(dom, img, None);
    }
}

/// The pixels set on `img` — also while the terminal has too few colors to
/// show them and the `alt` text stands in.
pub fn image(dom: &TuiDom, img: NodeId) -> Option<&ImageData> {
    dom.node(img).ext()?.image.as_deref().map(|s| &s.data)
}

/// The pixels `id` shows: those set on it, unless the terminal has too few
/// colors to show a picture (IMAGES) — the one question layout, paint and
/// the cascade ask of an image.
pub(crate) fn shown(dom: &Dom<TuiExt>, id: NodeId) -> Option<&ImageSlot> {
    let slot = dom.node(id).ext()?.image.as_deref()?;
    shows_pictures(dom).then_some(slot)
}

/// Whether the terminal has the colors for a picture: in two of sixteen a
/// cell it is noise.
pub(crate) fn shows_pictures(dom: &Dom<TuiExt>) -> bool {
    let depth = crate::style::cascade::document_color_depth(dom);
    !matches!(depth, ColorDepth::NoColor | ColorDepth::Ansi16)
}

fn is_img(dom: &Dom<TuiExt>, id: NodeId) -> bool {
    dom.node(id)
        .tag_name()
        .is_some_and(|t| t.eq_ignore_ascii_case("img"))
}

fn store(dom: &mut TuiDom, img: NodeId, slot: Option<Rc<ImageSlot>>) {
    let size = |slot: &Rc<ImageSlot>| (slot.data.width(), slot.data.height());
    let new = slot.as_ref().map(size);
    let mut old = None;
    if let Some(ext) = dom.node_mut(img).ext_mut() {
        old = std::mem::replace(&mut ext.image, slot);
    }
    // Its styles and its box do not hang on the pixels.
    if new.is_some() && old.as_ref().map(size) == new {
        if let Some(tracker) = crate::runtime::style_flush::published_tracker(dom) {
            tracker.mark_drawing();
        }
        return;
    }
    // No mutation record says so: the `App`'s tracker is told, which
    // restyles it (its `alt` text comes or goes), lays out and paints.
    if let Some(tracker) = crate::runtime::style_flush::published_tracker(dom).cloned() {
        tracker.mark_dirty(dom, img);
    }
}
