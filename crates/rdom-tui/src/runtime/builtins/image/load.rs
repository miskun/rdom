//! Which `<img>`s want a picture loaded, and what became of it (HTML
//! §4.8.4.3 "update the image data", adapted; IMAGES).
//!
//! An observer notes every `src` set or removed and every element
//! inserted; the `App` collects what they want before each frame
//! ([`take_wanted`]), has it loaded off the UI thread, and hands it over
//! ([`deliver`]) — which sets the pixels and fires `load` or `error`.
//!
//! - Setting `src` loads, also to the value it had and on an element not
//!   in the document. Inserting an `<img>` does when its `src` is not the
//!   one it last loaded, failed to, or was drawn over: a new element's, or
//!   a clone's of one that was still loading.
//! - A picture shown stays until the next one is ready, or fails.
//! - The last writer wins: [`set_image`](super::set_image) and
//!   [`clear_image`](super::clear_image) drop a load under way
//!   ([`app_wrote`]), a later `src` replaces what they set. Removing `src`
//!   takes off the picture it loaded, not one the app set. The same holds
//!   for what was written before there was an `App`, which alone loads.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rdom_core::{Mutation, MutationObserver, NodeId};

use super::{ImageData, ImageSlot, Origin, image, is_img, store};
use crate::ext::TuiExt;
use crate::runtime::image_loader::ImageLoadError;
use crate::{TuiDom, TuiEvent};

/// Where an `<img>` is with its picture ([`status`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ImageStatus {
    /// It has no picture and none is on its way: no `src` was read, or the
    /// picture was cleared.
    Empty,
    /// Its `src` is loading, or will from the next frame on; a picture it
    /// had still shows.
    Loading,
    /// It has a picture.
    Ready,
    /// Its `src` did not load, and why.
    Failed(ImageLoadError),
}

/// Where the `<img>` `img` is with its picture: why it shows its `alt`
/// text, if it does. (With 16 colors or fewer that shows also when it is
/// [`Ready`](ImageStatus::Ready).)
pub fn status(dom: &TuiDom, img: NodeId) -> ImageStatus {
    if let Some(loads) = shared(dom)
        && is_img(dom, img)
    {
        let loads = loads.borrow();
        if loads.observed && loads.is_unread(dom, img) {
            return ImageStatus::Loading;
        }
        match loads.states.get(&img).map(|s| &s.load) {
            Some(Load::UnderWay) => return ImageStatus::Loading,
            Some(Load::Failed(why)) => return ImageStatus::Failed(why.clone()),
            _ => {}
        }
    }
    match image(dom, img) {
        Some(_) => ImageStatus::Ready,
        None => ImageStatus::Empty,
    }
}

/// One element's request, by the ticket its load carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    img: NodeId,
    ticket: u64,
}

#[derive(Clone)]
enum Load {
    /// The app set or cleared the pixels itself.
    ByApp,
    UnderWay,
    Loaded,
    Failed(ImageLoadError),
}

#[derive(Clone)]
struct State {
    /// The request this is of: the result of an earlier one is dropped.
    ticket: u64,
    /// The element's `src` when this was written.
    src: Option<Rc<str>>,
    load: Load,
}

/// What a record asks for.
enum Asked {
    /// The `src` of this element was set or removed.
    Src(NodeId),
    /// This subtree was inserted.
    Inserted(NodeId),
}

#[derive(Default)]
struct Loads {
    asked: Vec<Asked>,
    states: HashMap<NodeId, State>,
    tickets: u64,
    /// An `App` watches the document, and loads.
    observed: bool,
}

/// Document data: the shared state.
#[derive(Clone)]
struct Shared(Rc<RefCell<Loads>>);

fn shared(dom: &TuiDom) -> Option<Rc<RefCell<Loads>>> {
    dom.document_data::<Shared>().map(|s| s.0.clone())
}

struct SrcObserver(Rc<RefCell<Loads>>);

impl MutationObserver<TuiExt> for SrcObserver {
    fn observe(&mut self, dom: &mut TuiDom, record: &Mutation) {
        match record {
            Mutation::AttributeChanged { id, name, .. } if name == "src" && is_img(dom, *id) => {
                self.0.borrow_mut().asked.push(Asked::Src(*id));
            }
            Mutation::ChildListChanged { added, .. } if !added.is_empty() => {
                let mut loads = self.0.borrow_mut();
                loads
                    .asked
                    .extend(added.iter().copied().map(Asked::Inserted));
            }
            _ => {}
        }
    }
}

/// The shared state, made if an app sets pixels before there is an `App`.
fn shared_or_new(dom: &mut TuiDom) -> Rc<RefCell<Loads>> {
    shared(dom).unwrap_or_else(|| {
        let loads = Rc::<RefCell<Loads>>::default();
        dom.set_document_data(Shared(loads.clone()));
        loads
    })
}

/// Watch `dom` for `<img src>`s, those in it now included (`App`'s
/// construction).
pub(crate) fn install(dom: &mut TuiDom) {
    let loads = shared_or_new(dom);
    {
        let mut loads = loads.borrow_mut();
        loads.observed = true;
        loads.asked.push(Asked::Inserted(dom.root()));
    }
    dom.add_mutation_observer(Box::new(SrcObserver(loads)));
}

/// The app set or cleared `img`'s pixels itself: no `src` read or asked
/// for before now may replace them. Returns the `src` it has now.
pub(super) fn app_wrote(dom: &mut TuiDom, img: NodeId) -> Option<Rc<str>> {
    let loads = shared_or_new(dom);
    let src = src_of(dom, img);
    let mut loads = loads.borrow_mut();
    loads.asked.retain(|a| !a.is_src_of(img));
    loads.set(img, src.clone(), Load::ByApp);
    src
}

fn src_of(dom: &TuiDom, img: NodeId) -> Option<Rc<str>> {
    dom.get_attribute(img, "src").map(Rc::from)
}

impl Asked {
    fn is_src_of(&self, img: NodeId) -> bool {
        matches!(self, Asked::Src(id) if *id == img)
    }
}

impl Loads {
    /// A new state for `img`, and the ticket its load is delivered by.
    fn set(&mut self, img: NodeId, src: Option<Rc<str>>, load: Load) -> Target {
        self.tickets += 1;
        let ticket = self.tickets;
        self.states.insert(img, State { ticket, src, load });
        Target { img, ticket }
    }

    /// Whether `img` has a `src` nothing has been made of yet.
    fn is_unread(&self, dom: &TuiDom, img: NodeId) -> bool {
        dom.has_attribute(img, "src")
            && (self.asked.iter().any(|a| a.is_src_of(img)) || self.is_another(dom, img))
    }

    /// Whether `img`'s `src` is not the one its state, or the pixels it was
    /// cloned with, were written under.
    fn is_another(&self, dom: &TuiDom, img: NodeId) -> bool {
        let slot = dom.node(img).ext().and_then(|ext| ext.image.as_deref());
        let written = match self.states.get(&img) {
            Some(state) => state.src.as_deref(),
            None => slot.and_then(|slot| slot.origin.src.as_deref()),
        };
        dom.get_attribute(img, "src") != written
    }
}

/// The sources to load since the last call, in the order they were asked
/// for, each with the elements that want it: one load serves all that ask
/// for a source together.
pub(crate) fn take_wanted(dom: &mut TuiDom) -> Vec<(String, Vec<Target>)> {
    let Some(loads) = shared(dom) else {
        return Vec::new();
    };
    let asked = std::mem::take(&mut loads.borrow_mut().asked);
    let mut wanted: Vec<(String, Vec<Target>)> = Vec::new();
    if asked.is_empty() {
        return wanted;
    }
    let mut by_src: HashMap<String, usize> = HashMap::new();
    let mut want = |dom: &TuiDom, img: NodeId| {
        let Some(src) = src_of(dom, img) else {
            return;
        };
        let target = loads
            .borrow_mut()
            .set(img, Some(src.clone()), Load::UnderWay);
        let at = *by_src.entry(src.to_string()).or_insert_with(|| {
            wanted.push((src.to_string(), Vec::new()));
            wanted.len() - 1
        });
        // Asked twice before this frame: its last ticket is the one.
        wanted[at].1.retain(|t| t.img != img);
        wanted[at].1.push(target);
    };
    for ask in asked {
        match ask {
            Asked::Src(img) if !dom.contains(img) => {}
            Asked::Src(img) if dom.has_attribute(img, "src") => want(dom, img),
            Asked::Src(img) => src_removed(dom, &loads, img),
            Asked::Inserted(root) if !dom.contains(root) => {}
            Asked::Inserted(root) => {
                let images: Vec<NodeId> = std::iter::once(root)
                    .chain(dom.descendants(root))
                    .filter(|&n| is_img(dom, n))
                    .collect();
                for img in images {
                    let another = loads.borrow().is_another(dom, img);
                    if another {
                        want(dom, img);
                    }
                }
            }
        }
    }
    // The elements dropped since.
    loads.borrow_mut().states.retain(|&id, _| dom.contains(id));
    wanted
}

fn src_removed(dom: &mut TuiDom, loads: &Rc<RefCell<Loads>>, img: NodeId) {
    let slot = dom.node(img).ext().and_then(|ext| ext.image.as_deref());
    match slot.map(|slot| slot.origin.by_app) {
        Some(true) => {
            loads.borrow_mut().set(img, None, Load::ByApp);
        }
        by_src => {
            loads.borrow_mut().states.remove(&img);
            if by_src.is_some() {
                store(dom, img, None);
            }
        }
    }
}

/// Whether `target` still waits for its load: the element lives, and
/// neither its `src` nor the app wrote it since.
pub(crate) fn is_waiting(dom: &TuiDom, target: Target) -> bool {
    dom.contains(target.img)
        && shared(dom).is_some_and(|loads| {
            loads
                .borrow()
                .states
                .get(&target.img)
                .is_some_and(|s| s.ticket == target.ticket && matches!(s.load, Load::UnderWay))
        })
}

/// Hand a finished load to the elements that wait for it: the pixels, then
/// `load`; or no picture, then `error`. Neither bubbles nor cancels.
/// Whether any of them was still waiting.
pub(crate) fn deliver(
    dom: &mut TuiDom,
    targets: &[Target],
    result: &Result<ImageData, ImageLoadError>,
) -> bool {
    let mut delivered = false;
    for &target in targets {
        // Asked for each: the listeners of the one before may have changed
        // it.
        if !is_waiting(dom, target) {
            continue;
        }
        delivered = true;
        let (slot, load, name) = match result {
            Ok(data) => {
                let origin = Origin {
                    by_app: false,
                    src: src_of(dom, target.img),
                };
                let slot = ImageSlot::from(data.clone(), origin);
                (Some(slot), Load::Loaded, "load")
            }
            Err(why) => (None, Load::Failed(why.clone()), "error"),
        };
        if let Some(loads) = shared(dom)
            && let Some(state) = loads.borrow_mut().states.get_mut(&target.img)
        {
            state.load = load;
        }
        store(dom, target.img, slot);
        let mut event = TuiEvent::new(name);
        event.event.bubbles = false;
        event.event.cancelable = false;
        event.event = event.event.clone().with_synthetic(true);
        crate::tui_event::dispatch_to_live(dom, target.img, &mut event);
    }
    delivered
}
