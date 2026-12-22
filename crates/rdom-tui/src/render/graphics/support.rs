//! Which terminals draw images as real pixels.

use rdom_style::color::ColorDepth;

/// How the terminal shows an image's real pixels
/// ([`App::with_image_support`](crate::App::with_image_support)).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum ImageSupport {
    /// It does not: images are half blocks, two colors a cell.
    #[default]
    HalfBlocks,
    /// The kitty graphics protocol with Unicode placeholders. Takes 24-bit
    /// color: at a lower color depth images are half blocks.
    KittyPlaceholders,
}

impl ImageSupport {
    /// What the terminal this process writes to does, guessed from its
    /// environment ([`detect`](Self::detect) has the table).
    /// [`App::new`](crate::App::new) uses it;
    /// [`App::with_image_support`](crate::App::with_image_support)
    /// overrides it.
    pub fn from_env() -> Self {
        Self::detect(|name| std::env::var(name).ok())
    }

    /// [`from_env`](Self::from_env) reading the variables through `var`.
    /// A list, not a query: a terminal may answer the protocol's query and
    /// not draw placeholders. [`KittyPlaceholders`](Self::KittyPlaceholders)
    /// goes to kitty (0.28 and later draw them, and it does not say its
    /// version) and Ghostty, by `TERM`, and by `TERM_PROGRAM` to those and
    /// to iTerm2 3.7.7 and later (`iTerm.app`). [`HalfBlocks`](Self::HalfBlocks)
    /// goes to any other: a multiplexer — GNU screen, Zellij, tmux — and
    /// an editor's terminal would have to pass the images on, WezTerm draws
    /// no placeholders, and a terminal started from one of the three has
    /// its variables but not its images (which is why `KITTY_WINDOW_ID`
    /// says nothing).
    pub fn detect(var: impl Fn(&str) -> Option<String>) -> Self {
        let term = var("TERM").unwrap_or_default();
        let program = var("TERM_PROGRAM").unwrap_or_default();
        let any = |names: &[&str]| names.iter().any(|v| var(v).is_some());
        let within = any(&["STY", "ZELLIJ", "TMUX", "NVIM", "INSIDE_EMACS"])
            || program == "tmux"
            || term.starts_with("screen")
            || term.starts_with("tmux");
        let draws = if within {
            false
        } else if term.contains("kitty") || term.contains("ghostty") {
            true
        } else if !(term.is_empty() || term.starts_with("xterm"))
            || any(&["ALACRITTY_WINDOW_ID", "VTE_VERSION", "XTERM_VERSION"])
        {
            // Another terminal, whatever `TERM_PROGRAM` it was started with.
            false
        } else {
            match program.to_ascii_lowercase().as_str() {
                "kitty" | "ghostty" => true,
                "iterm.app" => {
                    var("TERM_PROGRAM_VERSION").is_some_and(|v| version(&v) >= [3, 7, 7])
                }
                _ => false,
            }
        };
        if draws {
            Self::KittyPlaceholders
        } else {
            Self::HalfBlocks
        }
    }

    /// Whether placeholders are drawn at `depth`: the image's id is a
    /// 24-bit color.
    pub(crate) fn draws_pixels(self, depth: ColorDepth) -> bool {
        self == Self::KittyPlaceholders && depth == ColorDepth::TrueColor
    }
}

/// A version's first three numbers, 0 where one is missing (`3.7beta2` is
/// 3.7.0).
fn version(v: &str) -> [u32; 3] {
    let mut parts = v.trim().split('.').map(|p| {
        let digits = p.find(|c: char| !c.is_ascii_digit()).unwrap_or(p.len());
        p[..digits].parse().unwrap_or(0)
    });
    std::array::from_fn(|_| parts.next().unwrap_or(0))
}
