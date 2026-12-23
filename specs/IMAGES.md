# IMAGES — `<img>` and pixel `<canvas>` in the terminal

**Status:** done (2026-12-22), all five phases: `<img>` from `src` or `set_image`, as half blocks and as placeholders,
`opacity` and `filter` drawn on the pixels, `<canvas>` in pixels (`canvas::set_pixels`), and `rdom-capture`'s images of them.

**Goal:** `<img src alt>` is an ordinary replaced element: it lays out, clips, scrolls, stacks and gets
borders like any box. It shows real pixels where the terminal can and half-block cells everywhere else. A
`<canvas>` can be drawn in pixels through the same machinery.

**Reverses:** `DIVERGENCES.md` "No images, no SVG, no pixel painting", for `<img>` and `<canvas>`. CSS images
(`background-image`, gradients) and SVG stay out.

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
2. **Effects run on the pixels; the terminal gets the result.** `filter`'s color functions map every pixel, `opacity`
   goes into the alpha channel (the terminal blends it over the cell's background; a glyph beneath cannot show,
   a cell holds one). A background the faded group painted behind clear pixels is baked into them, up to four colors.
   While an animation moves `opacity` or a filter the cells are half blocks, sharp again when it settles: each value
   would be a whole upload a frame. What moves them another way still is one: a scroll timeline, a transition of a
   custom property they read, an app that sets `opacity` on a timer, the background behind clear pixels. A blend mode, a translucent cover and an image faded over another keep the half blocks. An effect never touches a placeholder's foreground color, which names the
   image. A glyph written over a cell replaces that piece of the image.
3. **A size in cells is that size; pixels only fill in what is not given.** `width: 10; height: 10` is 10 × 10 cells.
   With one side given the other follows the natural ratio; with neither, the natural size is taken at 8 image
   pixels a column and 16 a row, the scale media queries use, on every terminal. The terminal's real cell size
   (asked at startup) sets the resolution pixels are rendered at and the shape they are fitted by, never layout: where cells are
   not twice as tall as wide, a box that follows the picture's ratio keeps a strip empty rather than distort it (decided
   2026-12-22 on iTerm2's 14 × 34 cells, over sizing the box by the terminal). It amends DESIGN "Pixel lengths
   select, cells measure" for natural sizes and the `width` / `height` attributes only (which are CSS sizes at that
   scale, presentational hints as in HTML §15.4.3); CSS `width: 200px` stays invalid.
4. **`object-fit` and `object-position` ship with it** (CSS Images 3 §5.5), because a gallery of equal frames
   needs `contain`. rdom fits the pixels to the box itself, so both output paths show the same crop. The
   initial value is CSS's `fill`.
5. **Local files load by default; the network is the app's.** `src` takes a relative path (from the working
   directory, or a base the app sets), an absolute path, `file://` and `data:`. Any other scheme goes to the app's
   loader; with none, it is an `error`. rdom opens regular files only, up to a size cap, off the UI thread.
   A path is taken as written, not as a URL reference: `100%.png` is that file, and `a.png?v=2` is not `a.png`.
   `set_image(dom, id, pixels)` takes pixels made in memory; the last writer wins
   between it and `src`, and `clear_image` leaves the `alt` text. `load` and `error` fire as in HTML.
6. **Until an image is loaded, or when it fails, `alt` shows** as inline text. With `alt=""` nothing does. At 16 colors or fewer, or with
   `NO_COLOR`, `alt` shows too: a picture in two of sixteen colors a cell is noise.
7. **PNG, JPEG, WebP and GIF (first frame)**, recognised by content, not extension. Decoding is a cargo feature over
   the `image` crate, already in our build through `arboard`; without it, `set_image` still works, and so does a
   loader that returns pixels. On by default (`image-decoding`), as a `src` that shows nothing would surprise.
8. **Terminals are recognised from a list, not from a query alone.** iTerm2 is reported to have answered the
   kitty query before it drew placeholders. First list: kitty ≥ 0.28, Ghostty, iTerm2 ≥ 3.7.7 (its notes fix
   cropped placeholders there). Verified by eye on iTerm2 3.7.10 (2026-12-22): whole,
   cropped, and with text over it. Its cells there are 14 × 34 pixels, and it letterboxed a square image into 20 × 10
   cells, so rdom must render each surface at the box's exact pixel shape. Everything else, WezTerm and tmux included, gets half-blocks;
   `App::with_image_support` overrides.
9. **One pixel surface, two sources.** Fit, effects, upload, free and fallback belong to a surface that does not know
   whether a file or drawing code filled it.
10. **`<canvas>` gets a pixel callback beside its cell one.** It receives an RGBA buffer at the canvas's real pixel size
    (past 32 million pixels, coarser in the same shape) and whether the output is pixels or half-blocks. It runs when the canvas is marked changed or resized, not on
    every paint. Both callbacks may be set: cells paint over pixels (axis labels over a curve). Shapes and paths
    are the app's (`tiny-skia` or the like); rdom has no `getContext('2d')`. The app says it changed
    (`canvas::redraw`), as rdom cannot see what the callback reads. With too few colors for pictures and no cell
    callback, the canvas's content shows, HTML's fallback.
11. **A changed surface uploads under a new image id** (a whole redraw, on a cleared screen, sends the same one again), then its cells switch and the old one is freed, so a
    half-sent picture never shows.

## Limits and safety

- A source is read up to 64 MiB and decoded up to 64 Mi pixels, the size checked in the header before allocation; past
  either is an `error`, never an abort. Loading one picture takes about 512 MiB at most, besides what its
  decoder works in. A WebP's chunks are checked before its
  decoder reads it: it allocates what a chunk claims, before it looks whether the bytes are there. A panic in a decoder or the app's loader is that picture's `error`: it is caught, and
  the panic hook, which would restore the terminal under a running app, stays out of it.
- A path is checked to be a regular file before it is opened, as opening a device can act on it, and again on the open
  handle, opened without blocking, as it may have been swapped for a FIFO. On Windows a path to another machine
  (`\\server\share`) or a device (`CON`) is refused: opening the first sends the user's credentials.
- At most four sources load at a time. One replaced before it started is not loaded; the result of one replaced after is
  dropped. The threads are not joined at exit, so a loader stuck on a network cannot hold the app.
- **A frame on a virtual clock, or while recording, waits for the pictures it asked for**, so captures, tests and replays
  draw the same frames each run. On the wall clock nothing waits.
- What a file, server or loader put in a reason loses its control characters when shown.
- Upload happens once per surface content, rendered size and effect, in 4096-byte chunks, with replies silenced (`q=2`).
- Uploaded images are freed when their last element goes, and on exit **and panic** with the rest of the terminal state.
- An upload is at most 297 cells and 10,000 pixels a side (the protocol's marks, the terminals' limit): a box is a grid
  of tiles, 96 × 40 cells each, sent as they show. Beside what shows, at most 128 MiB of tiles stay held.
- `NO_COLOR` and the 16-color depth show `alt`: two quantized colors a cell are noise there.

Test catalogue: clip at each edge; scroll by one row; text and a dialog over an image; two images sharing a row;
the same `src` twice; removal while visible; resize; full redraw after `clear`; a panic mid-frame; a corrupt file; a FIFO or device as `src`;
a header claiming 65535×65535; a `src` containing escape bytes.

A cell notes the image and how its half block was painted, and is a placeholder only while it still looks so: any
later write, tint or blend gets the half block without having to know about images. An effect makes a surface derived
from the image's, remembered by it, so a value that stays is worked out and sent once. A whole redraw frees and sends the
images again, since the alternate screen and `ESC [2J` drop them; so does a change of the cell's pixel size.

## Phases

1. **Half-block `<img>`**: the surface, natural size, layout, `object-fit`, `alt`, effects, `set_image`. Every terminal.
2. **Placeholders**: the cell's image reference, cell size query, upload, free, terminal list, teardown.
3. **Pixel `<canvas>`**: the callback, its change mark, cells over pixels.
4. **Loading**: files, `data:`, the app's loader, decoding, `load` / `error`.
5. **Around it**: `rdom-capture` draws the real pixels in its PNG view and report when its environment says the terminal
   does (`images: "pixels"`), from what `Terminal::for_each_image_cell` gives; its grid stays the half blocks. `explain`
   says what an `<img>` shows and why. The showcase's Images page is a gallery and a chart.

Each phase ends with the two milestone reviews. Phases 1 and 2 together reproduce the screenshot that started this.

## Not in scope

Animated GIFs, `srcset` / `<picture>`, lazy loading, tmux passthrough, sixel, OSC 1337. Each can be added later
without changing the contract above; sixel and OSC 1337 would need the second compositor.

## Deferred

A blend mode shows half blocks (decision 2). Speed and memory: see the plan below.

## Plan: 0.7.1

**Status:** done (planned 2026-12-22, done 2026-12-23). A patch release: no public type changes, additions only.

Measured with the published 0.7.0, optimized, a 120 × 40 cell box on 14 × 34 pixel cells (iTerm2), median of 5, on a
busy machine (load 16), so the milliseconds are upper bounds; the sizes are exact.

| Picture | Decode | Frame, half blocks | Frame, pixels | Sent |
|---|---|---|---|---|
| 5000 × 3333 JPEG | 94 ms | 34 ms | 96 ms | 10.7 MB |
| 2000 × 3000 JPEG | 48 ms | 12 ms | 49 ms | 10.7 MB |
| 1600 × 1000 WebP | 26 ms | 4 ms | 33 ms | 10.7 MB |
| 800 × 600 PNG | 2 ms | 1 ms | 9 ms | 2.8 MB |

rdom's own work on the largest is about 0.2 s, of which decoding is in the background; the 1.4–2.5 s seen in the
viewer is mostly the bytes getting to the terminal. The app does nothing else while a frame draws and is written.

**Rules (decided 2026-12-23), above speed and memory:**

1. **`<img>` behaves as in a browser.** The same HTML and CSS give the same result, only faster or sharper: layout,
   clipping, scrolling, stacking, `object-fit`, effects. How pixels reach the terminal is never the app's concern.
2. **No step makes a picture look worse.** It is shown with every pixel the screen has room for, up to its own; pixels
   are left out only where several fall on one screen pixel.

0.7.0 breaks the second rule in two places:

- A box is sent at 2 M pixels at most. 120 × 40 cells of 14 × 34 pixels are 2.3 M already; a full 6K screen is 20 M.
- A box over 297 columns or rows, the most the placeholders can number, is half blocks. An 8000 × 6000 picture at its
  natural size is 1000 × 375 cells, so one in a scrolling `<div>` never shows real pixels.

**What the terminals do**, read in their sources on 2026-12-23 (kitty and Ghostty main, iTerm2 3.7.7 and 3.7.10):

| | kitty | Ghostty | iTerm2 |
|---|---|---|---|
| zlib (`o=z`), files and shared memory (`t=f`, `t`, `s`) | yes | yes | yes |
| Longest side of an image | 10,000 px | 10,000 px | 10,000 px |
| Storage | 320 MB | 320 MB | 320 MB |
| Placeholders showing a part of an image (`x`, `y`, `w`, `h`) | ignored | ignored | shown |

So one upload cannot serve several placeholder boxes everywhere, and a large box needs several images. **Placeholders
stay the only method:** they are cells, so rule 1 holds without more work. Direct placements (`a=p` without `U=1`) crop
and have no cell limit, but draw outside the grid: a second compositor for clipping, stacking and dialogs. Not needed.

In order:

1. **Tiles: full sharpness at any size.** *Done.* A box is one or more images of whole cells, about 2 M pixels each, at most 297
   cells and 10,000 pixels a side. Those that show are sent first, then those just outside; far ones are freed. No cap
   on a box's pixels. A tile has one cell more on each side than is printed, so the terminal, enlarging it, blends with
   the true neighbours and leaves no seam. Shrinking stays ours: iTerm2's sampler is plain linear, without mipmaps, and
   would skip pixels.
2. **Send fewer bytes, the same pixels.** *Done.* zlib, level 1: about 5 ms a megabyte, measured in Rust; photos get 20-30% smaller, drawings 75%. No alpha channel for an opaque
   tile (`f=24`). Cells with no picture in them are not sent; the strip inside a partly covered cell is, clear, as the
   ratio needs it. On the same machine, hand over a file, not shared memory (it would need `unsafe`, which rdom-tui
   forbids), once the terminal has answered that it could read one; over SSH and on any doubt, inline.
3. **Do not hold up the app.** *Done.* Fit, compress and encode on the loader's threads, half blocks showing until a tile is
   ready; write tiles between frames, so keys are answered meanwhile. Virtual clocks wait, as for loading. This changes
   the frame order, and files are read by another program: a design note first, with its races and attacks.
4. **Memory without loss.** *Done.* A large loaded picture keeps its file's bytes and a copy no longer than 1024 pixels,
   from which half blocks are averaged. Its pixels are decoded on the makers' threads, while tiles need them, and let go
   once every tile is sent; one whose box shows more than a quarter of them keeps them. Half blocks of a box wider than
   256 columns, or taller, need more than the copy: that frame decodes. Pictures from `set_image` stay the app's, and
   `rgba()` keeps what it gives. RGB for opaque pictures was dropped: `rgba()` returns a slice of RGBA.
5. **Scrolling and small changes.** *Done.* Sample a picture's half blocks once for its box, not again at each scroll step; new
   pixels of the same size repaint without laying out.
6. **Rough edges, all of them.** *Done.* A selection tints a picture; a translucent cover dims what is beneath it whatever
   its color; a flexed box follows its `aspect-ratio`; an inline `<img>` takes a percentage of a height its container has
   from its place; sheets, filmstrips and `whatif` images draw pixels; `explain` knows a pixel `<canvas>`; classes keep
   the order they were written in.

### Design: handing over tiles (steps 2 and 3)

Reviewed before any code (2026-12-23); the review's findings are worked in.

**By file** (`t=t`), only under `App::run` on Unix, where rdom reads the terminal's replies:

- At start, in the exchange that asks for the background color, a file of one pixel is offered with a query (`a=q`), one
  in the temporary directory and one in `/tmp`. Files go where the terminal answered `OK`, and only then: over SSH, in a
  container, or with a temporary directory it does not accept, tiles go inline. A late `OK` counts from when it comes.
- **After that no reply is asked for** (`q=2`): one still on its way at exit would be typed into the shell. A terminal
  works through its input in order, so a tile is held once its escape sequence is written, as inline; and all three
  delete a file as they open it, so *the file is gone* says it was read. One still there after 10 s turns files off: every
  picture is sent again, inline.
- A file is new (`create_new`, mode 0600), its path absolute, its name random and with `tty-graphics-protocol` in it, as
  the protocol asks. It is listed, process-wide, before it is created, and the list is emptied, files deleted, whenever
  TUI mode is left: exit, panic, suspend, SIGTERM. The lock is never held over I/O.
- At most 256 MiB lie unread; a tile past that goes inline.

**In the background** (step 3): a tile is `wanted`, `made`, then `held`. Paint asks; a thread makes it (fit, effects, file
or compressed base64); the app's thread writes it between frames; its cells show half blocks until it is held. On a
virtual clock, while recording, and in an app's own event loop, a frame makes and sends all it shows, as now.

- The pictures one element shows over time, in the same box, are a line (`graphics/background.rs`). While a new one is
  made the last one shows, all of it, so two never stand side by side; one begun is finished before the next is, so one
  that changes faster than it can be sent still moves.
- Small pictures, up to 512 × 512 pixels a frame by file and 8,000 pixels inline, are made and sent by the frame itself:
  they never show half blocks.
- Of several pictures to be made each has its turn, so one that keeps changing does not keep another from its pixels.
- The tiles just outside what shows are made once what shows is there, only by file: inline they would be in the way.
- Tiles have threads of their own: four loads stuck on a network would starve them. A job is contained as a load is: a
  panic fails that tile, which is not tried again each frame. A job holds a copy of what it needs, not the surface,
  whose count says whether a frame shows it.
- `Terminal` knows which tiles are held, and hands the backend a cell without its image while its tile is not; a cell
  whose tile's state changed, either way, is written again. `Backend` and `Buffer` do not change.
- A surface that replaces another of the same box keeps the old tiles on screen until its own are held, and a tile being
  written is finished: a chart redrawn faster than it can be sent stays sharp.
- Inline, whole chunks are written until about 8 ms have passed, then input is served. No other graphics command goes
  between two chunks; text may. A delete ends a transmission cut off by an exit; restoring starts with `ESC \`.
- No tile waits in a queue: as many are on their way as there are threads (4 at most), so what is made next is chosen by
  what shows then, and few lie in memory. A dropped one deletes its file.
- Leaving TUI mode waits, 0.2 s at most, for a file a thread is writing, and no more are written until a frame is drawn.
- A finished tile wakes the loop itself; such a wake is not a tick, so `on_tick` keeps its pace.

**Invariants**

1. A placeholder is on the screen only while its image is held, and an image is freed only after its last placeholder.
2. An escape sequence is never cut.
3. No file outlives the app, on exit or panic. A killed process leaves at most those not yet read. Accepted.
4. The buffer, and so every snapshot, capture and recording, is the same whatever the terminal has got.

**Attacks and races**, each a test: a file or link planted at the name; a full disk; a temporary directory missing or not
writable; an offer refused, unanswered, answered late, or an answer to no offer; a file never read; leaving with files
unread; a thread creating a file as the app exits; a tile scrolled away, changed, removed or resized at each stage; a
picture that changes faster than it is sent; a cleared screen, suspend or new cell size meanwhile; a panic between two
parts; a tile held without any cell of the buffer changing.

### Settled by eye and clock

**In iTerm2 3.7.10** (2026-12-23, on the enlarged 5000 × 3333 photo): no seam shows between tiles, with the
overlap or without; it stays, as other terminals may sample otherwise. Until the terminal answered, from Python, once
each, on a busy machine:

| Pixels | As in 0.7.0, no alpha | zlib | A file |
|---|---|---|---|
| 1680 × 1360, a 120 × 40 box | 2.32 s | 0.95 s | 0.14 s |
| 4900 × 3200, near a full 6K screen | 10.14 s | 12.53 s | 1.01 s |

So the file comes first in step 2. zlib is for where no file can be read; that it lost on the larger crop is mostly
sent size (33 of 63 MB) and Python's own time, to be measured again in Rust.

Later, not in a patch: animated GIFs, `srcset`, tmux passthrough, sixel.

**Done when:** an 8000 × 6000 picture in a scrolling `<div>` shows its own pixels wherever it is scrolled; the largest
test photo in a 120 × 40 box is on screen in iTerm2 in under 0.5 s; no frame holds up input for more than 50 ms; a
picture shown small keeps only its file and the pixels it shows; each with a benchmark or test that fails if it
regresses.
