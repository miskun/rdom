# IMAGES — `<img>` in the terminal

**Status:** proposed (2026-12-22). Nothing is implemented.

**Goal:** `<img src alt>` is an ordinary replaced element: it lays out, clips, scrolls, stacks and gets
borders like any box. It shows real pixels where the terminal can and half-block cells everywhere else.

**Reverses:** `DIVERGENCES.md` "No images, no SVG, no pixel painting", for `<img>` only. CSS images
(`background-image`, gradients), SVG and pixel `<canvas>` stay out.

## Why this fits rdom

The kitty graphics protocol has *Unicode placeholders*: the image is uploaded once, then each cell that shows
part of it prints U+10EEEE with combining marks for its row and column, and the image id as its foreground
color. An image is then text. rdom's clip, scroll, z-order and cell diff work on it unchanged, and overwriting
a cell removes that piece of the image. The other protocols (sixel, iTerm2's OSC 1337, plain kitty placements)
draw outside the grid and would need a second compositor for all of that.

## Decisions

1. **A cell carries the picture and its fallback.** Paint writes half-block cells (`▀`, two colors sampled from
   the image) plus an optional image reference (image, row, column, the background beneath). The backend
   alone chooses: placeholder if the terminal takes them, else the half-block already there. The buffer is
   therefore the same on every terminal, so snapshots, `VirtualScreen` and `rdom-capture` need no terminal.
2. **Anything that changes the cell drops the reference.** A glyph written over it, `opacity`, `filter`, a blend
   mode or a selection highlight leaves the half-block cell with the effect applied. Coarse but correct;
   the alternative is an effect corrupting the foreground color that names the image.
3. **An image pixel is a CSS pixel: 8 to a column, 16 to a row, on every terminal.** This is the scale media
   queries use. The terminal's real cell size is not used: it is in device pixels (images would halve on a
   Retina display) and it would make layout depend on the font. It amends DESIGN "Pixel lengths select, cells
   measure" for natural sizes and the `width` / `height` attributes only. CSS `width: 200px` stays invalid.
4. **`object-fit` and `object-position` ship with it** (CSS Images 3 §5.5), because a gallery of equal frames
   needs `contain`. rdom fits the pixels to the box itself, so both output paths show the same crop. The
   initial value is CSS's `fill`.
5. **The host loads; rdom never opens a file or a socket by itself.** `App::with_image_loader` maps a `src` to
   bytes, as `@import`'s loader does; `set_image(dom, id, pixels)` takes pixels made in memory. Markup from an
   untrusted source therefore cannot read a file. `load` and `error` fire as in HTML.
6. **Until an image is loaded, or when it fails, `alt` shows** as inline text. With `alt=""` nothing does.
7. **Decoding is a cargo feature** over the `image` crate (PNG, JPEG), which is already in our build through
   `arboard`. Without it, `set_image` still works.
8. **Terminals are recognised from a list, not from a query alone.** iTerm2 is reported to have answered the
   kitty query before it drew placeholders. First list: kitty ≥ 0.28, Ghostty, iTerm2 ≥ 3.7.7 (its notes fix
   cropped placeholders there). Everything else, WezTerm and tmux included, gets half-blocks;
   `App::with_image_support` overrides.

## Limits and safety

- Decoded size is capped before allocation; past the cap is an `error`, never an abort.
- Upload happens once per image and fitted size, in 4096-byte chunks, with replies silenced (`q=2`).
- Uploaded images are freed when their last element goes, and on exit **and panic** with the rest of the terminal state.
- An image side is at most 297 cells per upload (the protocol's row/column marks); larger ones fall back to half-blocks.
- `NO_COLOR` and the 16-color depth show `alt`: two quantized colors a cell are noise there.

Test catalogue: clip at each edge; scroll by one row; text and a dialog over an image; two images sharing a row;
the same `src` twice; removal while visible; resize; full redraw after `clear`; a panic mid-frame; a corrupt file;
a header claiming 65535×65535; a `src` containing escape bytes.

## Phases

1. **Half-block `<img>`**: pixels, natural size, layout, `object-fit`, `alt`, `set_image`. Useful on every terminal.
2. **Placeholders**: the cell's image reference, upload, free, terminal list, teardown.
3. **Loading**: loader, decode feature, `load` / `error`.
4. **Around it**: `rdom-capture` draws the real pixels in its PNG view, a showcase gallery page, docs.

Each phase ends with the two milestone reviews. Phases 1 and 2 together reproduce the screenshot that started this.

## Not in scope

Animated GIFs, `srcset` / `<picture>`, lazy loading, tmux passthrough, sixel, OSC 1337. Each can be added later
without changing the contract above; sixel and OSC 1337 would need the second compositor.
