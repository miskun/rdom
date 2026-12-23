//! What `explain` says of an `<img>`, or of a `<canvas>` drawn in pixels:
//! its picture, and why its `alt` text, half blocks or nothing shows instead
//! (IMAGES, `specs/IMAGES.md`).

use std::cell::OnceCell;

use rdom_tui::capture::{OpKind, PaintPart, PaintTrace};
use rdom_tui::core_api::NodeId;
use rdom_tui::render::TestBackend;
use rdom_tui::runtime::builtins::{canvas, image};
use rdom_tui::{App, ColorDepth, ImageStatus, ImageSupport};
use serde::Serialize;

/// The most characters of a `src` shown: a `data:` URL holds the file.
const MAX_SRC: usize = 120;

/// The frame's paint, traced once for all the elements explained, and only
/// if one of them has a picture.
pub(crate) type FramePaint = OnceCell<PaintTrace>;

/// The picture of an `<img>`, or of a `<canvas>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Picture {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
    /// `ready`, `loading`, `failed`, or `empty` (nothing to load, no pixels
    /// set). A `<canvas>`'s is `ready`.
    pub status: &'static str,
    /// Why it `failed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// An `<img>`'s size in pixels, `[width, height]`; a `<canvas>` has as
    /// many as its box on the terminal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pixels: Option<[u32; 2]>,
    /// `pixels`, `half-blocks`, `alt`, or `nothing`.
    pub shows: &'static str,
    /// Why not `pixels`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<&'static str>,
}

pub(super) fn picture(app: &App<TestBackend>, id: NodeId, paint: &FramePaint) -> Option<Picture> {
    let dom = app.dom();
    let tag = dom.node(id).tag_name()?;
    if canvas::has_pixels(dom, id) {
        let (shows, why) = shown(app, id, paint, true, false);
        return Some(Picture {
            src: None,
            status: "ready",
            error: None,
            pixels: None,
            shows,
            why,
        });
    }
    if !tag.eq_ignore_ascii_case("img") {
        return None;
    }
    let src = dom.get_attribute(id, "src").map(|src| {
        let mut short: String = src.chars().take(MAX_SRC).collect();
        if short.len() < src.len() {
            short.push('…');
        }
        short
    });
    let pixels = image::image(dom, id).map(|d| [d.width(), d.height()]);
    let (status, error) = match image::status(dom, id) {
        ImageStatus::Ready => ("ready", None),
        ImageStatus::Loading => ("loading", None),
        ImageStatus::Failed(why) => ("failed", Some(why.to_string())),
        _ => ("empty", None),
    };
    let has_alt = dom.get_attribute(id, "alt").is_some_and(|a| !a.is_empty());
    let (shows, why) = match shown(app, id, paint, pixels.is_some(), has_alt) {
        ("alt", None) => {
            let why = match status {
                "failed" => "its src did not load (error)",
                "loading" => "its src is loading",
                _ if src.is_some() => "the app cleared its picture",
                _ => "it has no src and no pixels were set",
            };
            ("alt", Some(why))
        }
        said => said,
    };
    Some(Picture {
        src,
        status,
        error,
        pixels,
        shows,
        why,
    })
}

/// What the element `id` shows, and why not pixels: of a picture, if it has
/// one, and its `alt` text, if it has some. `alt` for want of a picture is
/// the caller's to explain.
fn shown(
    app: &App<TestBackend>,
    id: NodeId,
    paint: &FramePaint,
    has_picture: bool,
    has_alt: bool,
) -> (&'static str, Option<&'static str>) {
    let few_colors = matches!(app.color_depth(), ColorDepth::Ansi16 | ColorDepth::NoColor);
    let trace = paint.get_or_init(|| app.trace_paint(app.terminal().size()));
    let cells = cells_showing(trace, id);
    if rdom_tui::capture::box_model(app.dom(), id).is_none() {
        ("nothing", Some("it has no box (display: none?)"))
    } else if !has_picture && !has_alt {
        ("nothing", Some("it has no picture and no alt text"))
    } else if few_colors && !has_alt {
        (
            "nothing",
            Some("16 colors or fewer cannot show a picture, and nothing stands in for it"),
        )
    } else if cells.is_empty() {
        (
            "nothing",
            Some(
                "none of it is painted: it is off screen, clipped, covered, hidden, fully transparent or of no size",
            ),
        )
    } else if few_colors && has_picture {
        ("alt", Some("16 colors or fewer cannot show a picture"))
    } else if !has_picture {
        ("alt", None)
    } else if cells
        .iter()
        .any(|&(x, y)| app.terminal().shows_pixels_at(x, y))
    {
        ("pixels", None)
    } else {
        ("half-blocks", Some(why_half_blocks(app)))
    }
}

fn why_half_blocks(app: &App<TestBackend>) -> &'static str {
    if app.image_support() == ImageSupport::HalfBlocks {
        "the environment's terminal draws no pixels (images: half-blocks)"
    } else if app.color_depth() != ColorDepth::TrueColor {
        "pixels need 24-bit color"
    } else {
        "its cells were changed after it was drawn (a tint, a blend mode, a highlight, an animation of opacity or filter)"
    }
}

/// The cells whose content — a picture's half blocks or its `alt` text — is
/// `id`'s, perhaps tinted by what is over them.
fn cells_showing(trace: &PaintTrace, id: NodeId) -> Vec<(u16, u16)> {
    let is_own = |node: Option<NodeId>, part: PaintPart| {
        node == Some(id)
            && matches!(
                part,
                PaintPart::Content
                    | PaintPart::Text
                    | PaintPart::Generated(_)
                    // A selected picture is tinted under its own name.
                    | PaintPart::Selection
            )
    };
    let mut cells: Vec<(u16, u16)> = trace
        .ops()
        .iter()
        .filter(|op| is_own(op.node, op.part))
        .map(|op| (op.x, op.y))
        .collect();
    cells.sort_unstable();
    cells.dedup();
    cells.retain(|&(x, y)| {
        let glyph = trace
            .painter_at(x, y)
            .is_some_and(|op| is_own(op.node, op.part));
        // A translucent paint over it keeps the glyph.
        glyph
            || trace
                .ops_at(x, y)
                .filter(|op| op.depth == 0 && op.kind != OpKind::Border)
                .filter(|op| !matches!(op.kind, OpKind::Blend { alpha } if alpha < 1.0))
                .last()
                .is_some_and(|op| is_own(op.node, op.part))
    });
    cells
}
