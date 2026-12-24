//! [`Location`]: where an app is — a path, a query and a fragment, as the
//! URL of a page has them, without a scheme and a host.
//!
//! Parsing and resolving follow the URL Standard's basic URL parser (§4.4)
//! for what an `href` without a scheme can hold, against a base with a
//! special scheme (§4.2), as a page on the web has.

use std::fmt;

/// Where an app is, as `window.location` says it for a page: the path, the
/// query and the fragment. Always absolute and normalized, so two with
/// the same [`href`](Self::href) are equal (`/pods` and `/pods/` are two).
///
/// ```
/// use rdom_core::Location;
///
/// let at = Location::parse("/pods/web%201?ns=prod#logs").unwrap();
/// match at.segments()[..] {
///     ["pods", name] => assert_eq!(name, "web 1"),
///     _ => unreachable!(),
/// }
/// assert_eq!(at.search_param("ns").as_deref(), Some("prod"));
/// assert_eq!(at.join("../nodes").unwrap().href(), "/nodes");
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    /// Percent-encoded, starts with `/`.
    pathname: String,
    /// Percent-encoded, without the `?`.
    query: Option<String>,
    /// Percent-encoded, without the `#`.
    fragment: Option<String>,
    /// The path's segments, percent-decoded.
    segments: Vec<String>,
}

impl Default for Location {
    /// `/`.
    fn default() -> Self {
        Self::new("/".into(), None, None)
    }
}

impl Location {
    fn new(pathname: String, query: Option<String>, fragment: Option<String>) -> Self {
        let mut segments: Vec<String> = pathname.split('/').skip(1).map(decode).collect();
        if segments.last().is_some_and(String::is_empty) {
            segments.pop();
        }
        Self {
            pathname,
            query,
            fragment,
            segments,
        }
    }

    /// Parse `href` as a link at `/`: [`join`](Self::join) there.
    pub fn parse(href: &str) -> Option<Self> {
        Self::default().join(href)
    }

    /// The scheme of `href`, as written: `https` of `https://x`, `None` of a
    /// relative one (`/a:b`, `#a:b`).
    pub fn scheme_of(href: &str) -> Option<&str> {
        let href = trim(href);
        let (scheme, _) = href.split_once(':')?;
        let ok = scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        ok.then_some(scheme)
    }

    /// Where a link with this `href` leads from here: `/a` from the top, `b`
    /// and `../b` beside and above the last segment, `?q` and `#id` on the
    /// same path. `None` for an `href` that is not in the app: one with a
    /// scheme (`https:`) or a host (`//host`).
    pub fn join(&self, href: &str) -> Option<Self> {
        let href: String = trim(href)
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .collect();
        if Self::scheme_of(&href).is_some() {
            return None;
        }
        let (rest, fragment) = split_once(&href, '#');
        let (path, query) = split_once(rest, '?');
        let is_slash = |c: char| matches!(c, '/' | '\\');
        let mut from = path.chars();
        let rooted = from.next().is_some_and(is_slash);
        if rooted && from.next().is_some_and(is_slash) {
            return None;
        }
        let fragment =
            fragment.map(|f| encode(f, |b| matches!(b, b' ' | b'"' | b'<' | b'>' | b'`')));
        let new_query =
            query.map(|q| encode(q, |b| matches!(b, b' ' | b'"' | b'#' | b'<' | b'>' | b'\'')));
        if path.is_empty() {
            let query = new_query.or_else(|| self.query.clone());
            return Some(Self::new(self.pathname.clone(), query, fragment));
        }
        // The segments, percent-encoded; the last one is what follows the
        // last slash.
        let mut segments: Vec<String> = Vec::new();
        if !rooted {
            segments = self.pathname[1..].split('/').map(str::to_owned).collect();
            segments.pop();
        }
        let mut parts = path.split(is_slash).peekable();
        if rooted {
            parts.next();
        }
        while let Some(part) = parts.next() {
            let last = parts.peek().is_none();
            match dots(part) {
                Some(n) => {
                    if n == 2 {
                        segments.pop();
                    }
                    if last {
                        segments.push(String::new());
                    }
                }
                None => segments.push(encode(part, |b| {
                    matches!(
                        b,
                        b' ' | b'"' | b'#' | b'<' | b'>' | b'?' | b'^' | b'`' | b'{' | b'}'
                    )
                })),
            }
        }
        Some(Self::new(
            format!("/{}", segments.join("/")),
            new_query,
            fragment,
        ))
    }

    /// All of it: `/pods/web?ns=prod#logs`.
    pub fn href(&self) -> String {
        self.to_string()
    }

    /// The path, percent-encoded: `/pods/web`.
    pub fn pathname(&self) -> &str {
        &self.pathname
    }

    /// The query with its `?`, percent-encoded; empty without one.
    pub fn search(&self) -> String {
        prefixed('?', &self.query)
    }

    /// The fragment with its `#`, percent-encoded; empty without one.
    pub fn hash(&self) -> String {
        prefixed('#', &self.fragment)
    }

    /// The path's segments, percent-decoded, to `match` a screen by. A slash
    /// at the end adds none: `/pods` and `/pods/` are both `["pods"]`, and
    /// `/` is `[]`.
    pub fn segments(&self) -> Vec<&str> {
        self.segments.iter().map(String::as_str).collect()
    }

    /// The first value of `name` in the query, decoded as a form's (`+` is a
    /// space): `URLSearchParams.get()`.
    pub fn search_param(&self, name: &str) -> Option<String> {
        self.search_params()
            .into_iter()
            .find_map(|(n, value)| (n == name).then_some(value))
    }

    /// The names and values in the query, in order, decoded as a form's.
    pub fn search_params(&self) -> Vec<(String, String)> {
        let decoded = |s: &str| decode(&s.replace('+', " "));
        self.query
            .iter()
            .flat_map(|q| q.split('&'))
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                (decoded(name), decoded(value))
            })
            .collect()
    }

    /// The `id` the fragment names, percent-decoded; `None` without a
    /// fragment.
    pub fn fragment_id(&self) -> Option<String> {
        self.fragment.as_deref().map(decode)
    }

    /// Whether the two differ in nothing but the fragment.
    pub fn same_page(&self, other: &Self) -> bool {
        self.pathname == other.pathname && self.query == other.query
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A path that starts with two slashes would read as a host (URL
        // Standard §4.5, the serializer's step 3).
        if self.pathname.starts_with("//") {
            f.write_str("/.")?;
        }
        f.write_str(&self.pathname)?;
        if let Some(query) = &self.query {
            write!(f, "?{query}")?;
        }
        if let Some(fragment) = &self.fragment {
            write!(f, "#{fragment}")?;
        }
        Ok(())
    }
}

/// `text` for one segment of a path or one value of a query, whatever is in
/// it: JavaScript's `encodeURIComponent`. Two texts are no segment of a path
/// even so: `.` and `..` are its dots in every spelling. Put a name that may
/// be one of them into the query.
///
/// ```
/// use rdom_core::{Location, encode_uri_component};
///
/// let name = "a/b?";
/// let at = Location::parse(&format!("/files/{}", encode_uri_component(name))).unwrap();
/// assert_eq!(at.segments(), ["files", "a/b?"]);
/// ```
pub fn encode_uri_component(text: &str) -> String {
    encode(text, |b| {
        !(b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            ))
    })
}

/// Without the C0 controls and spaces at the ends.
fn trim(href: &str) -> &str {
    href.trim_matches(|c: char| c <= ' ')
}

fn split_once(s: &str, at: char) -> (&str, Option<&str>) {
    match s.split_once(at) {
        Some((before, after)) => (before, Some(after)),
        None => (s, None),
    }
}

/// 1 or 2 for a segment of one or two dots, some maybe as `%2e`.
fn dots(segment: &str) -> Option<usize> {
    let plain = segment.to_ascii_lowercase().replace("%2e", ".");
    match plain.as_str() {
        "." => Some(1),
        ".." => Some(2),
        _ => None,
    }
}

/// Percent-encode the bytes `special` names, and those no part of a URL
/// holds: controls and what is not ASCII.
fn encode(s: &str, special: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if !(b' '..=b'~').contains(&b) || special(b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(char::from(b));
        }
    }
    out
}

/// Percent-decode (URL Standard §1.3), what is no UTF-8 replaced. A `%`
/// without two hex digits stays.
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let hex = |i: usize| bytes.get(i).and_then(|&b| char::from(b).to_digit(16));
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) = (hex(i + 1), hex(i + 2))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn prefixed(mark: char, part: &Option<String>) -> String {
    match part {
        Some(p) if !p.is_empty() => format!("{mark}{p}"),
        _ => String::new(),
    }
}

#[cfg(test)]
#[path = "location_tests.rs"]
mod tests;
