# Bundled font

`unscii-16.hex` is **unscii-16** by Viznut, an 8×16 bitmap font (a few
glyphs 16×16), in GNU Unifont's `.hex` format: one glyph per line,
`codepoint:bitmap`, 32 hex digits for an 8×16 glyph and 64 for a 16×16 one.

Source: <http://viznut.fi/unscii/unscii-16.hex>, fetched 2026-11-07,
SHA-256 `2642c8b748fa81f24d76772d70c55faa720d98fadfec8133daf89136c5c8bfb1`.

License: the unscii variants other than `unscii-16-full` are in the
**public domain** (the project page: "'unscii-16-full' falls under GPL
because of how Unifont is licensed; the other variants are in the Public
Domain."). This is `unscii-16`, not `unscii-16-full`.

rdom-capture's rasterizer draws text with it; nothing else of unscii is
bundled.

## Additions

`rdom-additions.hex` holds glyphs unscii-16 lacks that TUI apps draw as
markers, key names and chips (`✔ ✗ ✘ › ‹ ∙ ⏎ ⌃ ⌥ ⇤ ⇥ ⇅ ⇲ ⚿ ⏲ ⟳ �`;
miskun/rdom#1), in the same format and metrics (8×16, 2-pixel strokes).
They were drawn for rdom-capture and are licensed as the crate is (MIT).
The rasterizer takes an addition only where unscii has no glyph; a test
holds that none shadows one of unscii's.
