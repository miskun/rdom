//! The deterministic environment a session runs an app in
//! (`specs/CAPTURE.md` §Deterministic environment).
//!
//! A capture is a function of the app build, the fixture, this
//! environment, the input log, the edits and the virtual time. Everything
//! an `App` would otherwise read from the terminal or the process — size,
//! color depth, the SGR extensions, the color scheme, the media
//! preferences — is set here and never probed. The clipboard and the URL
//! opener are in-memory, so a session never touches the user's system.
//!
//! [`Environment::app`] builds an `App` with every setting applied; the
//! session applies them again after
//! [`CaptureApp::build`](crate::CaptureApp::build) returns ([`Environment::enforce`]), so an
//! app that sets one of them itself is overridden, not trusted.

use std::io;
use std::rc::Rc;

use rdom_tui::render::{Terminal, TestBackend};
use rdom_tui::runtime::selection::clipboard::MemoryClipboard;
use rdom_tui::runtime::url_opener::MemoryUrlOpener;
use rdom_tui::{
    App, ColorDepth, ColorScheme, Contrast, ImageSupport, Location, MediaPreferences,
    SgrCapabilities, Stylesheet, TuiDocAccessors, TuiDom,
};
use serde::{Deserialize, Serialize};

/// The environment a session runs an app in. Every field has a default,
/// so a request names only what it changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct Environment {
    /// The terminal's size in cells.
    pub viewport: Viewport,
    /// How many colors the terminal shows.
    pub color_depth: Depth,
    /// The color scheme the terminal reports.
    pub color_scheme: Scheme,
    /// The SGR extensions the terminal reads.
    pub sgr: Sgr,
    /// How the terminal shows an `<img>`'s and a `<canvas>`'s pixels.
    pub images: Images,
    /// `prefers-reduced-motion: reduce`.
    pub reduced_motion: bool,
    /// `prefers-reduced-transparency: reduce`.
    pub reduced_transparency: bool,
    /// `prefers-contrast`.
    pub contrast: ContrastPreference,
    /// `forced-colors: active`.
    pub forced_colors: bool,
    /// Frames per second while anything animates.
    pub animation_fps: u16,
    /// Where the app starts, which says the screen it shows:
    /// `/notes/2/edit`. `None`: where the app starts by itself, mostly `/`.
    pub location: Option<String>,
}

impl Default for Environment {
    fn default() -> Self {
        Environment {
            viewport: Viewport {
                width: 120,
                height: 40,
            },
            color_depth: Depth::TrueColor,
            color_scheme: Scheme::Dark,
            sgr: Sgr::Extended,
            images: Images::HalfBlocks,
            reduced_motion: false,
            reduced_transparency: false,
            contrast: ContrastPreference::NoPreference,
            forced_colors: false,
            animation_fps: 60,
            location: None,
        }
    }
}

/// A terminal size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub width: u16,
    pub height: u16,
}

/// How many colors the terminal shows ([`ColorDepth`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Depth {
    #[serde(rename = "truecolor")]
    TrueColor,
    #[serde(rename = "256")]
    Ansi256,
    #[serde(rename = "16")]
    Ansi16,
    #[serde(rename = "none")]
    NoColor,
}

impl Depth {
    /// The runtime's depth.
    pub fn color_depth(self) -> ColorDepth {
        match self {
            Depth::TrueColor => ColorDepth::TrueColor,
            Depth::Ansi256 => ColorDepth::Ansi256,
            Depth::Ansi16 => ColorDepth::Ansi16,
            Depth::NoColor => ColorDepth::NoColor,
        }
    }
}

/// The color scheme the terminal reports ([`ColorScheme`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Dark,
    Light,
}

impl Scheme {
    /// The runtime's scheme.
    pub fn color_scheme(self) -> ColorScheme {
        match self {
            Scheme::Dark => ColorScheme::Dark,
            Scheme::Light => ColorScheme::Light,
        }
    }
}

/// The SGR extensions the terminal reads ([`SgrCapabilities`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum Sgr {
    /// ECMA-48's common subset.
    Basic,
    /// The underline styles and color, and the overline.
    Extended,
}

impl Sgr {
    /// The runtime's capabilities.
    pub fn capabilities(self) -> SgrCapabilities {
        match self {
            Sgr::Basic => SgrCapabilities::BASIC,
            Sgr::Extended => SgrCapabilities::EXTENDED,
        }
    }
}

/// How the terminal shows pictures ([`ImageSupport`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Images {
    /// As cells of two colors each, as most terminals, and tmux, do.
    HalfBlocks,
    /// In real pixels, as kitty, Ghostty and iTerm2 do: the image views draw
    /// them.
    Pixels,
}

impl Images {
    /// The runtime's support.
    pub fn support(self) -> ImageSupport {
        match self {
            Images::HalfBlocks => ImageSupport::HalfBlocks,
            Images::Pixels => ImageSupport::KittyPlaceholders,
        }
    }
}

/// `prefers-contrast` ([`Contrast`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum ContrastPreference {
    NoPreference,
    More,
    Less,
    Custom,
}

impl ContrastPreference {
    /// The runtime's preference.
    pub fn contrast(self) -> Contrast {
        match self {
            ContrastPreference::NoPreference => Contrast::NoPreference,
            ContrastPreference::More => Contrast::More,
            ContrastPreference::Less => Contrast::Less,
            ContrastPreference::Custom => Contrast::Custom,
        }
    }
}

impl Environment {
    /// This environment at a `width` × `height` viewport.
    pub fn with_viewport(mut self, width: u16, height: u16) -> Self {
        self.viewport = Viewport { width, height };
        self
    }

    /// This environment with the app started at `href`.
    pub fn with_location(mut self, href: impl Into<String>) -> Self {
        self.location = Some(href.into());
        self
    }

    /// Whether every value is one a session can run: a viewport of at
    /// least one cell each way, a frame rate above zero, and a location in an
    /// app (no `https://…`).
    pub fn validate(&self) -> Result<(), String> {
        if self.viewport.width == 0 || self.viewport.height == 0 {
            return Err(format!(
                "viewport must be at least 1×1, got {}×{}",
                self.viewport.width, self.viewport.height
            ));
        }
        if self.animation_fps == 0 {
            return Err("animation_fps must be above 0".to_string());
        }
        if let Some(href) = &self.location
            && Location::parse(href).is_none()
        {
            return Err(format!("location {href:?} is not a location in an app"));
        }
        Ok(())
    }

    /// The media preferences this environment reports.
    pub fn media_preferences(&self) -> MediaPreferences {
        MediaPreferences::new()
            .with_reduced_motion(self.reduced_motion)
            .with_reduced_transparency(self.reduced_transparency)
            .with_contrast(self.contrast.contrast())
            .with_forced_colors(self.forced_colors)
    }

    /// A headless `App` over `dom` and `stylesheet`, sized to the
    /// viewport, with every setting of this environment applied.
    pub fn app(&self, dom: TuiDom, stylesheet: Stylesheet) -> io::Result<App<TestBackend>> {
        let backend = TestBackend::new(self.viewport.width, self.viewport.height);
        let app = App::with_backend(dom, stylesheet, Terminal::new(backend)?)?;
        self.locate(self.enforce(app))
            .map_err(|why| io::Error::new(io::ErrorKind::InvalidInput, why))
    }

    /// `app` started at this environment's location, if it is not there. One
    /// that drew while it was built has started, so it goes there. An error
    /// names the `href` that it did not go to.
    pub(crate) fn locate(&self, app: App<TestBackend>) -> Result<App<TestBackend>, String> {
        let Some(href) = &self.location else {
            return Ok(app);
        };
        let at = app.dom().location();
        if Location::parse(href).as_ref() == Some(&at) {
            return Ok(app);
        }
        app.with_location(href)
            .map_err(|why| format!("the app does not start at {href:?}: {why}"))
    }

    /// `app` with every setting of this environment applied, whatever the
    /// app set itself: the color depth, the SGR extensions, how pictures show, the color
    /// scheme, the media preferences, the frame rate, a steady caret, the
    /// virtual clock (no frame reads the wall clock), no mouse re-arm on
    /// stdout (which carries the protocol), an in-memory clipboard and URL
    /// opener. The viewport is checked, not set: see
    /// [`Environment::check_viewport`]. The location is
    /// [`app`](Self::app)'s and the session's to set, as an app may refuse it.
    pub fn enforce(&self, app: App<TestBackend>) -> App<TestBackend> {
        let mut app = app
            .with_sgr_capabilities(self.sgr.capabilities())
            .with_image_support(self.images.support())
            .with_color_depth(self.color_depth.color_depth())
            .with_color_scheme(self.color_scheme.color_scheme())
            .with_media_preferences(self.media_preferences())
            .with_animation_frame_rate(self.animation_fps)
            .with_caret_blink(None)
            .with_virtual_clock()
            .with_mouse_rearm(false)
            .with_clipboard(Box::new(MemoryClipboard::new()))
            .with_url_opener(Rc::new(MemoryUrlOpener::new()));
        app.terminal_mut().backend_mut().clear_bytes();
        app
    }

    /// An error when `app`'s terminal is not the viewport's size: an app
    /// built its own backend at another size.
    pub fn check_viewport(&self, app: &App<TestBackend>) -> Result<(), String> {
        let size = app.terminal().size();
        if (size.width, size.height) != (self.viewport.width, self.viewport.height) {
            return Err(format!(
                "the app's terminal is {}×{}, the environment asks for {}×{}; build it with Environment::app",
                size.width, size.height, self.viewport.width, self.viewport.height
            ));
        }
        Ok(())
    }
}
