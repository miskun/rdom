//! Unit + property tests for [`Buffer`](super::Buffer): construction,
//! Unicode-width-aware writes, clipping, bulk operations, and diffing.

use super::*;
use crate::render::{CellDiff, Color, Modifier, Style};
use proptest::prelude::*;

fn ascii_style() -> Style {
    Style::new()
        .fg(Color::Rgb(255, 0, 0))
        .add_modifier(Modifier::BOLD)
}

// ── Construction + indexing ──────────────────────────────────────

#[test]
fn empty_has_correct_cell_count() {
    let b = Buffer::empty(Rect::new(0, 0, 10, 5));
    assert_eq!(b.content.len(), 50);
    assert!(b.content.iter().all(|c| *c == Cell::EMPTY));
}

#[test]
fn filled_has_expected_cell() {
    let mut c = Cell::new("X");
    c.fg = Color::Rgb(0, 0, 255);
    let b = Buffer::filled(Rect::new(0, 0, 3, 2), c.clone());
    for cell in &b.content {
        assert_eq!(*cell, c);
    }
}

#[test]
fn index_of_inside_and_outside() {
    let b = Buffer::empty(Rect::new(10, 20, 5, 4));
    assert_eq!(b.index_of(10, 20), Some(0));
    assert_eq!(b.index_of(14, 23), Some(19)); // last cell
    assert_eq!(b.index_of(9, 20), None); // left of
    assert_eq!(b.index_of(15, 20), None); // right edge (exclusive)
    assert_eq!(b.index_of(10, 24), None); // below
}

#[test]
fn cell_returns_copy_of_initial_empty() {
    let b = Buffer::empty(Rect::new(0, 0, 3, 3));
    assert_eq!(b.cell(0, 0), Some(&Cell::EMPTY));
    assert_eq!(b.cell(99, 99), None);
}

// ── set_string (Unicode-width-aware) ─────────────────────────────

#[test]
fn ascii_set_string() {
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let end = b.set_string(0, 0, "hello", ascii_style());
    assert_eq!(end, (5, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "h");
    assert_eq!(b.cell(4, 0).unwrap().symbol(), "o");
    assert_eq!(b.cell(0, 0).unwrap().fg, Color::Rgb(255, 0, 0));
}

#[test]
fn control_chars_are_skipped_not_written_as_cells() {
    // The `unicode-width` crate reports width 1 for LF/TAB/CR, but
    // writing a control char into a cell would emit raw \n / \t into
    // the ANSI stream and move the terminal cursor. set_stringn must
    // treat control chars as width-0 and skip them entirely.
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let end = b.set_string(0, 0, "\n  \n\t\r  AB", ascii_style());
    // Cursor advanced by the 4 space/ASCII graphemes that survived
    // plus AB = 2 + 2 + 2 = 6. Control chars did not advance it.
    assert_eq!(end, (6, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), " ");
    assert_eq!(b.cell(1, 0).unwrap().symbol(), " ");
    assert_eq!(b.cell(2, 0).unwrap().symbol(), " ");
    assert_eq!(b.cell(3, 0).unwrap().symbol(), " ");
    assert_eq!(b.cell(4, 0).unwrap().symbol(), "A");
    assert_eq!(b.cell(5, 0).unwrap().symbol(), "B");
}

#[test]
fn cjk_advances_by_two_cells_not_three_bytes() {
    // THE Unicode-width invariant. "中" is 3 bytes UTF-8, 1 codepoint,
    // 1 grapheme, 2 cells wide. Cursor must end at x=2, not x=3
    // (bytes) and not x=1 (codepoints).
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let end = b.set_string(0, 0, "中", ascii_style());
    assert_eq!(end, (2, 0), "CJK must advance by visible cell width");
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "中");
    assert!(b.cell(1, 0).unwrap().is_spacer());
}

#[test]
fn emoji_cursor_advance() {
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let end = b.set_string(0, 0, "🦀A", ascii_style());
    // 🦀 (width 2) + "A" (width 1) = 3 cells.
    assert_eq!(end, (3, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "🦀");
    assert!(b.cell(1, 0).unwrap().is_spacer());
    assert_eq!(b.cell(2, 0).unwrap().symbol(), "A");
}

#[test]
fn zwj_family_is_one_grapheme() {
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let fam = "👨\u{200D}👩\u{200D}👧"; // family emoji
    let end = b.set_string(0, 0, fam, ascii_style());
    assert_eq!(end, (2, 0), "ZWJ family must be one wide glyph");
    // The primary cell carries the full ZWJ sequence.
    assert_eq!(b.cell(0, 0).unwrap().symbol(), fam);
    assert!(b.cell(1, 0).unwrap().is_spacer());
}

#[test]
fn combining_mark_folds_into_grapheme() {
    // "é" as "e\u{0301}" is 2 codepoints but 1 grapheme, width 1.
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let end = b.set_string(0, 0, "e\u{0301}f", ascii_style());
    assert_eq!(end, (2, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "e\u{0301}");
    assert_eq!(b.cell(1, 0).unwrap().symbol(), "f");
}

#[test]
fn regional_indicator_flag_is_one_grapheme_width_2() {
    let mut b = Buffer::empty(Rect::new(0, 0, 10, 1));
    let end = b.set_string(0, 0, "🇺🇸", ascii_style());
    assert_eq!(end, (2, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "🇺🇸");
    assert!(b.cell(1, 0).unwrap().is_spacer());
}

#[test]
fn mixed_ascii_cjk_emoji() {
    let mut b = Buffer::empty(Rect::new(0, 0, 20, 1));
    // "A" (1) + "中" (2) + "🦀" (2) + "B" (1) = 6 cells
    let end = b.set_string(0, 0, "A中🦀B", ascii_style());
    assert_eq!(end, (6, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "A");
    assert_eq!(b.cell(1, 0).unwrap().symbol(), "中");
    assert!(b.cell(2, 0).unwrap().is_spacer());
    assert_eq!(b.cell(3, 0).unwrap().symbol(), "🦀");
    assert!(b.cell(4, 0).unwrap().is_spacer());
    assert_eq!(b.cell(5, 0).unwrap().symbol(), "B");
}

// ── Clipping / truncation ────────────────────────────────────────

#[test]
fn clip_past_right_edge_stops() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 1));
    let end = b.set_string(0, 0, "0123456789", ascii_style());
    assert_eq!(end, (5, 0));
    assert_eq!(b.cell(4, 0).unwrap().symbol(), "4");
    // No cell past the edge.
    assert_eq!(b.cell(5, 0), None);
}

#[test]
fn wide_glyph_clipped_at_right_edge_emits_ellipsis() {
    // Buffer 5 wide; write "中中中" (6 cells requested). Only 2 full
    // wide glyphs fit (4 cells) + 1 cell left → the last wide glyph
    // gets replaced with `…`.
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 1));
    let end = b.set_string(0, 0, "中中中", ascii_style());
    assert_eq!(end, (5, 0));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "中");
    assert_eq!(b.cell(2, 0).unwrap().symbol(), "中");
    assert_eq!(b.cell(4, 0).unwrap().symbol(), "…");
}

#[test]
fn set_stringn_enforces_max_width() {
    let mut b = Buffer::empty(Rect::new(0, 0, 20, 1));
    let end = b.set_stringn(0, 0, "hello world", 5, ascii_style());
    assert_eq!(end, (5, 0));
    assert_eq!(b.cell(4, 0).unwrap().symbol(), "o");
    assert_eq!(b.cell(5, 0).unwrap().symbol(), " "); // untouched blank
}

#[test]
fn row_out_of_range_is_noop() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 1));
    let end = b.set_string(0, 5, "hello", ascii_style());
    assert_eq!(end, (0, 5));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), " "); // untouched
}

#[test]
fn x_past_right_edge_is_noop() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 1));
    let end = b.set_string(99, 0, "hello", ascii_style());
    assert_eq!(end, (99, 0));
}

// ── Style writes ─────────────────────────────────────────────────

#[test]
fn set_style_preserves_symbol() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 1));
    b.set_string(0, 0, "hi", Style::new());
    b.set_style(0, 0, Style::new().fg(Color::Rgb(255, 0, 0)));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "h");
    assert_eq!(b.cell(0, 0).unwrap().fg, Color::Rgb(255, 0, 0));
}

#[test]
fn set_char_writes_single_codepoint() {
    let mut b = Buffer::empty(Rect::new(0, 0, 3, 1));
    b.set_char(1, 0, 'X', Style::new().fg(Color::Rgb(0, 128, 0)));
    assert_eq!(b.cell(1, 0).unwrap().symbol(), "X");
    assert_eq!(b.cell(1, 0).unwrap().fg, Color::Rgb(0, 128, 0));
}

// ── fill ─────────────────────────────────────────────────────────

#[test]
fn fill_overwrites_region() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 3));
    b.fill(Rect::new(1, 1, 3, 1), Cell::new("#"));
    assert_eq!(b.cell(0, 0).unwrap().symbol(), " ");
    assert_eq!(b.cell(1, 1).unwrap().symbol(), "#");
    assert_eq!(b.cell(2, 1).unwrap().symbol(), "#");
    assert_eq!(b.cell(3, 1).unwrap().symbol(), "#");
    assert_eq!(b.cell(4, 1).unwrap().symbol(), " ");
    assert_eq!(b.cell(1, 0).unwrap().symbol(), " ");
}

#[test]
fn fill_clips_to_buffer() {
    let mut b = Buffer::empty(Rect::new(0, 0, 3, 3));
    // Overflow past the right — should not panic, only cells 0..2 in x get filled.
    b.fill(Rect::new(0, 0, 100, 100), Cell::new("#"));
    for x in 0..3 {
        for y in 0..3 {
            assert_eq!(b.cell(x, y).unwrap().symbol(), "#");
        }
    }
}

// ── clear ────────────────────────────────────────────────────────

#[test]
fn clear_restores_all_empty() {
    let mut b = Buffer::empty(Rect::new(0, 0, 3, 3));
    b.set_string(0, 0, "hello", Style::new().fg(Color::Rgb(255, 0, 0)));
    b.clear();
    for c in &b.content {
        assert_eq!(*c, Cell::EMPTY);
    }
}

// ── merge ────────────────────────────────────────────────────────

#[test]
fn merge_copies_overlapping_cells() {
    let mut dst = Buffer::empty(Rect::new(0, 0, 5, 3));
    let mut src = Buffer::empty(Rect::new(1, 1, 3, 1));
    src.set_string(1, 1, "foo", Style::new());
    dst.merge(&src);
    assert_eq!(dst.cell(1, 1).unwrap().symbol(), "f");
    assert_eq!(dst.cell(2, 1).unwrap().symbol(), "o");
    assert_eq!(dst.cell(3, 1).unwrap().symbol(), "o");
    assert_eq!(dst.cell(0, 0).unwrap().symbol(), " "); // untouched
}

#[test]
fn merge_non_overlapping_is_noop() {
    let before = Buffer::empty(Rect::new(0, 0, 3, 3));
    let mut dst = before.clone();
    let src = Buffer::filled(Rect::new(100, 100, 3, 3), Cell::new("X"));
    dst.merge(&src);
    assert_eq!(dst, before);
}

// ── resize ───────────────────────────────────────────────────────

#[test]
fn resize_preserves_intersection() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 3));
    b.set_string(0, 0, "hello", Style::new().fg(Color::Rgb(255, 0, 0)));
    let changed = b.resize(Rect::new(0, 0, 3, 5));
    assert!(changed);
    // "hel" preserved; "lo" dropped.
    assert_eq!(b.cell(0, 0).unwrap().symbol(), "h");
    assert_eq!(b.cell(2, 0).unwrap().symbol(), "l");
    assert_eq!(b.cell(2, 4).unwrap().symbol(), " "); // new cell, empty
}

#[test]
fn resize_identity_returns_false() {
    let mut b = Buffer::empty(Rect::new(0, 0, 5, 3));
    assert!(!b.resize(Rect::new(0, 0, 5, 3)));
}

// ── diff ─────────────────────────────────────────────────────────

#[test]
fn diff_empty_on_identical() {
    let a = Buffer::empty(Rect::new(0, 0, 10, 5));
    let b = Buffer::empty(Rect::new(0, 0, 10, 5));
    assert_eq!(a.diff_iter(&b).count(), 0);
}

#[test]
fn diff_yields_changed_cells() {
    let a = Buffer::empty(Rect::new(0, 0, 5, 1));
    let mut b = a.clone();
    b.set_string(2, 0, "ab", Style::new());
    let diffs: Vec<_> = b
        .diff_iter(&a)
        .map(|(x, y, c)| (x, y, c.symbol().to_string()))
        .collect();
    assert_eq!(diffs, vec![(2, 0, "a".into()), (3, 0, "b".into())]);
}

#[test]
fn diff_skips_spacer_cells() {
    let a = Buffer::empty(Rect::new(0, 0, 5, 1));
    let mut b = a.clone();
    // "中" writes primary at 0 + spacer at 1.
    b.set_string(0, 0, "中", Style::new());
    let diffs: Vec<_> = b.diff_iter(&a).collect();
    assert_eq!(diffs.len(), 1);
    assert_eq!(diffs[0].0, 0);
    assert_eq!(diffs[0].2.symbol(), "中");
}

#[test]
fn diff_honors_skip_flag() {
    let a = Buffer::empty(Rect::new(0, 0, 3, 1));
    let mut b = a.clone();
    b.set_string(0, 0, "abc", Style::new());
    b.cell_mut(1, 0).unwrap().diff = CellDiff::Skip;
    let positions: Vec<_> = b.diff_iter(&a).map(|(x, _, _)| x).collect();
    assert_eq!(positions, vec![0, 2]);
}

#[test]
fn diff_honors_always_update() {
    let a = Buffer::empty(Rect::new(0, 0, 3, 1));
    let mut b = a.clone();
    // Cells are identical to `a` but we force `AlwaysUpdate` on one.
    b.cell_mut(1, 0).unwrap().diff = CellDiff::AlwaysUpdate;
    let positions: Vec<_> = b.diff_iter(&a).map(|(x, _, _)| x).collect();
    assert_eq!(positions, vec![1]);
}

// ── Property tests ───────────────────────────────────────────────

proptest! {
    #[test]
    fn set_string_cursor_matches_unicode_width(s in r"[A-Za-z0-9\u{4e00}-\u{9fff}\u{1f300}-\u{1f5ff} ]{0,20}") {
        let mut b = Buffer::empty(Rect::new(0, 0, 100, 1));
        let expected = unicode_width::UnicodeWidthStr::width(s.as_str()) as u16;
        let (end_x, _) = b.set_string(0, 0, &s, Style::new());
        prop_assert_eq!(
            end_x,
            expected.min(100),
            "cursor advance must equal UnicodeWidthStr::width, not s.len() or s.chars().count()"
        );
    }

    #[test]
    fn spacer_after_every_wide_glyph(s in r"[\u{4e00}-\u{9fff}A-Za-z]{0,15}") {
        // After any write, every cell with cell_width == 2 is followed
        // by a spacer (or the buffer right edge).
        let mut b = Buffer::empty(Rect::new(0, 0, 50, 1));
        b.set_string(0, 0, &s, Style::new());
        for x in 0..49 {
            let c = b.cell(x, 0).unwrap();
            if c.cell_width() == 2 {
                let next = b.cell(x + 1, 0).unwrap();
                prop_assert!(next.is_spacer(), "cell at x={} is wide but x+1 is not a spacer", x);
            }
        }
    }

    #[test]
    fn resize_preserves_overlapping_symbols(
        w1 in 1u16..30, h1 in 1u16..10,
        w2 in 1u16..30, h2 in 1u16..10
    ) {
        let mut b = Buffer::empty(Rect::new(0, 0, w1, h1));
        // Paint each cell with its (x, y) as a char (mod 94 for printable ASCII).
        for y in 0..h1 {
            for x in 0..w1 {
                let ch = char::from_u32(33 + ((x as u32 + y as u32 * 31) % 94)).unwrap();
                b.set_char(x, y, ch, Style::new());
            }
        }
        let snapshot = b.clone();
        b.resize(Rect::new(0, 0, w2, h2));
        // Intersection cells match.
        for y in 0..h1.min(h2) {
            for x in 0..w1.min(w2) {
                prop_assert_eq!(
                    b.cell(x, y).unwrap().symbol(),
                    snapshot.cell(x, y).unwrap().symbol()
                );
            }
        }
    }

    #[test]
    fn diff_self_vs_self_is_empty(w in 1u16..20, h in 1u16..5) {
        let a = Buffer::empty(Rect::new(0, 0, w, h));
        prop_assert_eq!(a.diff_iter(&a).count(), 0);
    }
}

// ── Group compositing (`composite_group`) ─────────────────────────

const WHITE: Color = Color::Rgb(255, 255, 255);
const RED: Color = Color::Rgb(255, 0, 0);

fn fg_style(fg: Color) -> Style {
    Style::new().fg(fg)
}

/// A one-row backdrop holding `text` in red, and a layer cloned from it.
fn backdrop_and_layer(width: u16, text: &str) -> (Buffer, Buffer) {
    let mut backdrop = Buffer::empty(Rect::new(0, 0, width, 1));
    backdrop.set_string(0, 0, text, fg_style(RED));
    let layer = backdrop.clone();
    (backdrop, layer)
}

/// Simulate an opaque `fill_bg` in the layer: blank glyph, reset fg,
/// the fill colour, and the cell's border state occluded.
fn layer_fill(layer: &mut Buffer, x: u16, bg: Color) {
    let cell = layer.cell_mut(x, 0).unwrap();
    cell.set_symbol(" ");
    cell.fg = Color::Reset;
    cell.bg = bg;
    layer.clear_border_at(x, 0);
}

fn contribution(fg: Color) -> BorderContribution {
    BorderContribution {
        style: rdom_style::layout::BorderStyle::Solid,
        fg,
        weight: rdom_style::layout::BorderWeight::Light,
        priority: BorderContribution::pack_priority(1, 0),
        corner_style: rdom_style::layout::CornerStyle::Square,
        side: BorderSide::Top,
    }
}

#[test]
fn composite_alpha_zero_leaves_backdrop_untouched() {
    let (mut backdrop, mut layer) = backdrop_and_layer(3, "abc");
    layer.set_string(0, 0, "xyz", fg_style(WHITE));
    layer_fill(&mut layer, 2, WHITE);
    layer.add_border_dir(1, 0, DIR_E, contribution(WHITE));
    let before = backdrop.clone();
    backdrop.composite_group(&layer, 0.0);
    assert_eq!(backdrop, before);
    assert_eq!(
        backdrop.border_dir_at(1, 0, DIR_E),
        BorderDirState::default()
    );
}

#[test]
fn composite_reset_fg_glyph_blends_from_the_canvas_fg() {
    let (mut backdrop, mut layer) = backdrop_and_layer(3, "");
    layer.set_string(0, 0, "H", Style::new());
    backdrop.composite_group(&layer, 0.5);
    let cell = backdrop.cell(0, 0).unwrap();
    assert_eq!(cell.symbol(), "H");
    // Canvas fg (white) at 0.5 over the canvas bg (black).
    assert_eq!(cell.fg, Color::Rgb(128, 128, 128));
}

#[test]
fn composite_low_alpha_keeps_a_visible_backdrop_glyph() {
    let (mut backdrop, mut layer) = backdrop_and_layer(1, "a");
    layer.set_string(0, 0, "b", fg_style(WHITE));
    let mut low = backdrop.clone();
    low.composite_group(&layer, 0.3);
    assert_eq!(low.cell(0, 0).unwrap().symbol(), "a");
    assert_eq!(low.cell(0, 0).unwrap().fg, RED);
    backdrop.composite_group(&layer, 0.5);
    assert_eq!(backdrop.cell(0, 0).unwrap().symbol(), "b");
}

#[test]
fn composite_low_alpha_glyph_over_a_blank_backdrop_fades_in() {
    let (mut backdrop, mut layer) = backdrop_and_layer(1, "");
    layer.set_string(0, 0, "b", fg_style(WHITE));
    backdrop.composite_group(&layer, 0.2);
    let cell = backdrop.cell(0, 0).unwrap();
    assert_eq!(cell.symbol(), "b");
    assert_eq!(cell.fg, Color::Rgb(51, 51, 51));
}

#[test]
fn composite_tints_a_backdrop_glyph_under_a_translucent_background() {
    let (mut backdrop, mut layer) = backdrop_and_layer(1, "a");
    layer_fill(&mut layer, 0, WHITE);
    backdrop.composite_group(&layer, 0.9);
    let cell = backdrop.cell(0, 0).unwrap();
    assert_eq!(cell.symbol(), "a");
    assert_eq!(cell.bg, Color::Rgb(230, 230, 230));
    // 0.9 · white + 0.1 · red.
    assert_eq!(cell.fg, Color::Rgb(255, 230, 230));
}

#[test]
fn composite_glyph_carries_the_layer_link_state() {
    let (mut backdrop, mut layer) = backdrop_and_layer(2, "ab");
    backdrop.set_link_range(0, 0, 2, Some("https://under"));
    layer.set_link_range(0, 0, 2, Some("https://under"));
    // The layer paints an unlinked glyph at 0 and only a bg at 1.
    layer.set_string(0, 0, "x", fg_style(WHITE));
    layer.cell_mut(0, 0).unwrap().set_link(None);
    layer_fill(&mut layer, 1, WHITE);
    backdrop.composite_group(&layer, 0.6);
    assert_eq!(backdrop.cell(0, 0).unwrap().link(), None);
    assert_eq!(backdrop.cell(1, 0).unwrap().link(), Some("https://under"));
}

#[test]
fn composite_wide_layer_glyph_keeps_its_spacer() {
    let (mut backdrop, mut layer) = backdrop_and_layer(3, "abc");
    layer.set_string(0, 0, "中", fg_style(WHITE));
    backdrop.composite_group(&layer, 0.6);
    assert_eq!(backdrop.cell(0, 0).unwrap().symbol(), "中");
    assert!(backdrop.cell(1, 0).unwrap().is_spacer());
    assert_eq!(backdrop.cell(2, 0).unwrap().symbol(), "c");
}

#[test]
fn composite_wide_layer_glyph_over_a_backdrop_wide_glyph_leaves_no_orphan_spacer() {
    let (mut backdrop, mut layer) = backdrop_and_layer(3, "a中");
    layer.set_string(0, 0, "中", fg_style(WHITE));
    backdrop.composite_group(&layer, 0.6);
    assert_eq!(backdrop.cell(0, 0).unwrap().symbol(), "中");
    assert!(backdrop.cell(1, 0).unwrap().is_spacer());
    assert!(
        !backdrop.cell(2, 0).unwrap().is_spacer(),
        "the backdrop's spacer lost its primary"
    );
}

#[test]
fn composite_glyph_over_a_backdrop_spacer_clears_the_wide_primary() {
    let (mut backdrop, mut layer) = backdrop_and_layer(3, "中");
    layer.set_string(1, 0, "x", fg_style(WHITE));
    backdrop.composite_group(&layer, 0.6);
    assert_eq!(backdrop.cell(1, 0).unwrap().symbol(), "x");
    assert_ne!(
        backdrop.cell(0, 0).unwrap().cell_width(),
        2,
        "a wide primary must not survive without its spacer"
    );
}

#[test]
fn composite_blends_the_border_colour_the_layer_added() {
    let (mut backdrop, mut layer) = backdrop_and_layer(1, "");
    layer.add_border_dir(0, 0, DIR_E, contribution(WHITE));
    backdrop.composite_group(&layer, 0.5);
    let winner = backdrop.border_dir_at(0, 0, DIR_E).winner.unwrap();
    assert_eq!(winner.fg, Color::Rgb(128, 128, 128));
}

#[test]
fn composite_low_alpha_border_yields_to_a_visible_backdrop_glyph() {
    let (mut backdrop, mut layer) = backdrop_and_layer(1, "a");
    layer.add_border_dir(0, 0, DIR_E, contribution(WHITE));
    backdrop.composite_group(&layer, 0.3);
    assert_eq!(
        backdrop.border_dir_at(0, 0, DIR_E),
        BorderDirState::default()
    );
    assert_eq!(backdrop.cell(0, 0).unwrap().symbol(), "a");
}

#[test]
fn composite_tints_a_backdrop_border_under_a_translucent_background() {
    let (mut backdrop, _) = backdrop_and_layer(1, "");
    backdrop.add_border_dir(0, 0, DIR_E, contribution(RED));
    let mut layer = backdrop.clone();
    layer_fill(&mut layer, 0, WHITE);
    backdrop.composite_group(&layer, 0.5);
    let winner = backdrop.border_dir_at(0, 0, DIR_E).winner.unwrap();
    // 0.5 · white + 0.5 · red.
    assert_eq!(winner.fg, Color::Rgb(255, 128, 128));
}

// ── Translucent writes reuse a scratch layer (C3G-TRANSLUCENT-FAST) ──

/// A fill in the color already there covers what lies under it all the
/// same (TINT-SAME-COLOR-1): half-black over black dims the text.
#[test]
fn a_translucent_fill_of_the_same_color_tints_the_glyphs() {
    let black = Color::Rgb(0, 0, 0);
    let mut buf = Buffer::empty(Rect::new(0, 0, 3, 1));
    let text = Style::default().fg(Color::Rgb(200, 100, 50)).bg(black);
    buf.set_string(0, 0, "ab", text);
    buf.tint(Rect::new(0, 0, 1, 1), Color::rgba(0, 0, 0, 128));
    let dimmed = buf.cell(0, 0).unwrap();
    assert_eq!((dimmed.symbol(), dimmed.bg), ("a", black));
    assert_eq!(dimmed.fg, Color::Rgb(100, 50, 25));
    assert_eq!(buf.cell(1, 0).unwrap().fg, Color::Rgb(200, 100, 50));
}

/// A layer that sets the background it finds under what it keeps — a
/// highlighted row — covers neither the glyph nor the border there.
#[test]
fn a_background_set_under_a_border_does_not_dim_it() {
    let (black, white) = (Color::Rgb(0, 0, 0), Color::Rgb(255, 255, 255));
    let mut buf = Buffer::empty(Rect::new(0, 0, 2, 1));
    buf.set_string(0, 0, "a ", Style::default().fg(white).bg(black));
    buf.add_border_dir(1, 0, DIR_E, contribution(white));
    let mut layer = buf.copy_region(buf.area);
    layer.tint(Rect::new(0, 0, 2, 1), black);
    buf.composite_group(&layer, 0.5);
    assert_eq!(buf.cell(0, 0).unwrap().fg, white);
    assert_eq!(buf.border_dir_at(1, 0, DIR_E).winner.unwrap().fg, white);
}

/// CSS Color 4 §4.2: a translucent write composites through a layer.
/// The layer is the buffer's kept scratch, not a fresh allocation per
/// write: once a write has sized it, a 1×1 translucent `set_style` /
/// `set_symbol` allocates nothing — and still composites as before.
#[test]
fn translucent_single_cell_writes_allocate_nothing() {
    use crate::test_alloc::allocations_in;
    let mut buf = Buffer::filled(Rect::new(0, 0, 8, 2), {
        let mut c = Cell::EMPTY;
        c.set_bg(Color::Rgb(0, 0, 255));
        c
    });
    let half_red = Style::new().bg(Color::Rgba(255, 0, 0, 128));
    let half_green_text = Style::new().fg(Color::Rgba(0, 255, 0, 128));
    // Warm-up: the first translucent write sizes the scratch layer.
    buf.set_style(0, 0, half_red);
    let n = allocations_in(|| {
        buf.set_style(1, 0, half_red);
        buf.set_symbol(2, 0, "x", half_green_text);
        buf.set_symbol(3, 1, "y", half_red.fg(Color::Rgba(0, 255, 0, 128)));
    });
    assert_eq!(n, 0, "allocations in three 1×1 translucent writes");
    // The writes composited: red at 50% over blue.
    assert_eq!(buf.cell(1, 0).unwrap().bg, Color::Rgb(128, 0, 127));
    assert_eq!(buf.cell(2, 0).unwrap().symbol(), "x");
}
