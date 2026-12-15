# Collage

A Windows desktop app (Rust + egui) to build photo collages with a live preview, swap photos by
drag and drop, and export the result as a large JPEG or PNG. The editor's interaction and layout
algorithms follow the collage editor of [PIC](https://github.com/froggy744/PIC) (MIT licence).

## Run

```powershell
cargo run --release                      # start empty
cargo run --release -- "C:\Photos\Trip"  # start with every image of a folder
```

On this PC programs may only run from `C:\GBW_MyPrograms`, so `.cargo/config.toml` sends the
build there: the app is `C:\GBW_MyPrograms\rust-target\release\collage.exe`.

Run the tests with `cargo test`.

## Using it

- **Start:** *Add Folder…* (every image in a folder, sorted by name), *Add Photos*, or drop
  files or a folder on the window.
- **Layout:** *Mosaic* (varied tiles), *Smart AI* (searches for a balanced focal layout, giving
  busier photos more room), *Grid*. *Shuffle* tries another arrangement.
- **Canvas:** orientation, Fit (whole photo) / Fill (crop), aspect ratio (1:1, 4:3, 3:2, 16:9,
  A5/A4/A3, US paper, custom), background colour.
- **Appearance:** round corners (up to circles), spacing, photo border (colour, thickness, gap,
  opacity).
- **On the canvas:** drag a photo onto another to swap them. Scroll to zoom inside a tile,
  Shift+drag or middle-drag to reposition, double-click to reset. Right-click: rotate, reset,
  replace, remove. Ctrl+Z / Ctrl+Shift+Z undo and redo.
- **Create Collage…:** JPEG (quality) or PNG; size as a preset long edge (1280 px to 12000 px),
  a custom long edge, megapixels, a print size in cm/in at a DPI, or the paper size at a DPI.
  The ratio and orientation of the collage are always kept; spacing, borders and corners scale
  with the size. Photos are re-read from the original files at full resolution, the DPI is
  written into the file, and the dialog warns when photos would be enlarged. The editable
  project can be saved next to the image (`.collage.json`) and reopened with *Open Project…*.

## Code

| File | Role |
| --- | --- |
| `model.rs` | Project, photos, options and their defaults |
| `arrangement.rs`, `layout.rs`, `smart_mosaic.rs`, `rng.rs` | Grid / Mosaic / Smart AI layouts (ported from PIC) |
| `geometry.rs` | Tile, crop, corner and border geometry shared by preview and export |
| `imaging.rs` | Decoding with EXIF orientation, previews, folder scan, visual-interest score |
| `render.rs`, `export.rs` | Full-resolution render, sizes, JPEG/PNG with DPI |
| `history.rs` | Undo / redo |
| `app.rs` | The egui window |

Developer aid: `COLLAGE_SCREENSHOT=out.png` makes the app save a screenshot of its window once
loaded and exit (`COLLAGE_SCREENSHOT_EXPORT=1` opens the export dialog first).
