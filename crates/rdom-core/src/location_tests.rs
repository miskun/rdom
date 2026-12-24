//! [`Location`] against the URL Standard. The cases marked WPT are those of
//! web-platform-tests' `url/resources/urltestdata.json` with the base
//! `http://example.org/foo/bar`, without the origin.

use super::{Location, encode_uri_component};

/// `(href, pathname, search, hash)`, resolved at `/foo/bar`.
const WPT: &[(&str, &str, &str, &str)] = &[
    ("/", "/", "", ""),
    ("/bar", "/bar", "", ""),
    ("bar", "/foo/bar", "", ""),
    ("", "/foo/bar", "", ""),
    ("  \t", "/foo/bar", "", ""),
    ("#", "/foo/bar", "", ""),
    ("#β", "/foo/bar", "", "#%CE%B2"),
    ("#;?", "/foo/bar", "", "#;?"),
    ("?", "/foo/bar", "", ""),
    ("/#", "/", "", ""),
    ("?q=1#f", "/foo/bar", "?q=1", "#f"),
    ("/..//localhost//pig", "//localhost//pig", "", ""),
    ("/.", "/", "", ""),
    ("/./", "/", "", ""),
    ("/foo/.", "/foo/", "", ""),
    ("/foo/bar/..", "/foo/", "", ""),
    ("/foo/bar/../ton", "/foo/ton", "", ""),
    ("/foo/bar/../ton/../../a", "/a", "", ""),
    ("/foo/../../../ton", "/ton", "", ""),
    ("/foo/%2e", "/foo/", "", ""),
    ("/foo/%2e%2", "/foo/%2e%2", "", ""),
    ("/foo/%2e./%2e%2e/.%2e/%2e.bar", "/%2e.bar", "", ""),
    ("////../..", "", "", ""),
    ("/foo/bar//../..", "/foo/", "", ""),
    ("/foo%2Ehtml", "/foo%2Ehtml", "", ""),
    ("/foo%2fbar", "/foo%2fbar", "", ""),
    ("/foo%2zbar", "/foo%2zbar", "", ""),
    ("/foo\t%91", "/foo%91", "", ""),
    ("/foo bar", "/foo%20bar", "", ""),
    ("/\u{7f}%7f", "/%7F%7f", "", ""),
    ("/@asdf%40", "/@asdf%40", "", ""),
    ("/你好你好", "/%E4%BD%A0%E5%A5%BD%E4%BD%A0%E5%A5%BD", "", ""),
    ("/foo/bar?baz=\"'<>`", "/foo/bar", "?baz=%22%27%3C%3E`", ""),
    ("/a#b\"<>`{}", "/a", "", "#b%22%3C%3E%60{}"),
    ("\\x\\hello", "/x/hello", "", ""),
    ("/a^b`c{d}|e", "/a%5Eb%60c%7Bd%7D|e", "", ""),
    ("x\ny\tz", "/foo/xyz", "", ""),
    ("a/b:c", "/foo/a/b:c", "", ""),
    ("/a#b?c", "/a", "", "#b?c"),
    ("/a?b#c#d", "/a", "?b", "#c#d"),
];

#[test]
fn an_href_resolves_as_the_url_standard_says() {
    let base = Location::parse("/foo/bar").unwrap();
    for &(href, pathname, search, hash) in WPT {
        let Some(at) = base.join(href) else {
            assert_eq!(pathname, "", "{href:?} is not in the app");
            continue;
        };
        assert_eq!(at.pathname(), pathname, "{href:?}");
        assert_eq!(at.search(), search, "{href:?}");
        assert_eq!(at.hash(), hash, "{href:?}");
    }
}

/// What a location says, parsed again, is the same location.
#[test]
fn a_location_is_its_own_href() {
    let base = Location::parse("/foo/bar?q").unwrap();
    for &(href, ..) in WPT {
        if let Some(at) = base.join(href) {
            assert_eq!(Location::parse(&at.href()), Some(at), "{href:?}");
        }
    }
}

#[test]
fn an_empty_href_and_a_fragment_keep_the_query() {
    let at = Location::parse("/a?q=1#x").unwrap();
    assert_eq!(at.join("").unwrap().href(), "/a?q=1");
    assert_eq!(at.join("#y").unwrap().href(), "/a?q=1#y");
    assert_eq!(at.join("?r").unwrap().href(), "/a?r");
    assert_eq!(at.join("b").unwrap().href(), "/b");
}

#[test]
fn an_href_with_a_scheme_or_a_host_is_not_in_the_app() {
    for href in [
        "https://x",
        "mailto:a@b",
        "javascript:alert(1)",
        "java\nscript:x",
        " \u{1}app:thing",
        "//host/a",
        "/\\host",
        "\\\\host",
        "/\t/host",
        "a:b",
    ] {
        assert_eq!(Location::parse(href), None, "{href:?}");
    }
    assert_eq!(Location::scheme_of("HTTPS://x"), Some("HTTPS"));
    for relative in ["/a:b", "#a:b", "?a:b", "a/b:c", "1a:b", ":a", ""] {
        assert_eq!(Location::scheme_of(relative), None, "{relative:?}");
    }
}

#[test]
fn segments_are_decoded_and_split_only_at_slashes() {
    let segments = |href: &str| {
        let at = Location::parse(href).unwrap();
        at.segments()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(segments("/"), Vec::<String>::new());
    assert_eq!(segments("/pods"), ["pods"]);
    assert_eq!(segments("/pods/"), ["pods"]);
    assert_eq!(segments("/a//b"), ["a", "", "b"]);
    assert_eq!(segments("/a%2Fb/%C3%A9%zz%FF"), ["a/b", "é%zz\u{fffd}"]);
}

#[test]
fn search_params_decode_as_a_form() {
    let at = Location::parse("/?q=a+b%26c&empty&q=2&&=x").unwrap();
    let expected = [("q", "a b&c"), ("empty", ""), ("q", "2"), ("", "x")];
    let expected = expected.map(|(n, v)| (n.to_owned(), v.to_owned()));
    assert_eq!(at.search_params(), expected);
    assert_eq!(at.search_param("q").as_deref(), Some("a b&c"));
    assert_eq!(at.search_param("none"), None);
}

#[test]
fn an_encoded_component_comes_back_whole() {
    for text in ["a/b?c#d", "é 1%", "..x", "\u{1b}[2J", "a\tb\n", "+&="] {
        let encoded = encode_uri_component(text);
        let at = Location::parse(&format!("/x/{encoded}?v={encoded}")).unwrap();
        assert_eq!(at.segments(), ["x", text]);
        assert_eq!(at.search_param("v").as_deref(), Some(text));
        assert!(!at.href().contains(char::is_control));
    }
}
