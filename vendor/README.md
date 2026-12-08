# Vendored crates

## i-slint-renderer-software 1.19.1

An unmodified copy of the crate as published on crates.io (its licences in
`LICENSES/`), with one change in `path.rs`, `render_path_with_style`, marked
"claude-usage patch":

- Before: the path's mask was drawn into each rectangle of the dirty region
  (`region.iter_box()`). A dirty region merges rectangles and they may
  overlap, so wherever they did, a translucent path was blended twice:
  partial frames drew the area under a Models chart line darker in a box,
  and the anti-aliased edges of lines and hover dots thicker. A frame drawn
  from nothing was right, so the marks stayed until that part was repainted.
- After: the mask is drawn into `region.iter()`, the same pixels as
  rectangles that do not overlap (what every other kind of item already
  uses, through `foreach_ranges`).

Checked by `--selftest repaint` (src/selftest/repaint.rs). Drop this copy and
the `[patch.crates-io]` entry in Cargo.toml once Slint ships the fix.
