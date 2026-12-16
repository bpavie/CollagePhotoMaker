# Collage

A small Windows desktop app, written in Rust, to turn a folder of photos into a collage. It
shows a live preview, lets you rearrange photos by dragging one onto another, and exports the
result as a large JPEG or PNG, for screens or for print up to A1, while keeping the collage's
aspect ratio and orientation.

![The collage editor: settings on the left, live preview on the right](docs/screenshot.png)

The editor is modelled on the collage editor of **[PIC](https://github.com/froggy744/PIC)**, a
native photo gallery by the PIC contributors. Its layouts (Mosaic, Smart AI, Grid), its options
and the way you interact with the canvas follow PIC's. See [Credits](#credits).

## Getting started

1. Run `collage.exe`.
2. Click **Choose Folder…** (or **Add Folder…**) and pick a folder of photos. Every image in it
   is added, sorted by file name. You can also:
   - drop a folder or image files onto the window,
   - add single files with **Add Photos**,
   - start the app with a folder: `collage.exe "C:\Photos\Trip"`.
3. Pick a layout and canvas, arrange the photos, then click **Create Collage…** to export.

Supported images: JPEG, PNG, WebP, TIFF, BMP, GIF. Phone photos are shown upright using their
EXIF orientation.

## The editor

### Layout

| Layout | What it does |
| --- | --- |
| **Mosaic** | Varied tile sizes with no dominant photo. |
| **Smart AI** | Searches many arrangements and keeps the most balanced one, giving busier, more colourful photos more room. |
| **Grid** | Uniform tiles; photos are cropped to fill them. |
| **Overlap** | Photos laid out like prints on a table: each slightly overlaps its neighbours, is tilted a little, and casts a soft shadow. Selecting it turns on a white border if there was none. |

**Shuffle** reorders the photos and builds a new arrangement.

With **Overlap** selected, three more controls appear: **Overlap** (how far photos reach over
their neighbours), **Tilt** (the largest tilt, up to 15°) and **Shadow**. Changing them keeps the
composition; Shuffle gives a new one. The whole arrangement is scaled so every tilted photo stays
fully inside the canvas.

### Canvas

- **Orientation:** Portrait or Landscape.
- **Photo scaling:** **Fit** shows each whole photo (tiles follow the photo shapes); **Fill**
  crops photos so tiles are completely covered. Grid always fills.
- **Aspect ratio:** Square 1:1, 4:3, 3:2, 16:9, A5, A4, A3, A2, A1, US Letter, US Legal,
  US Tabloid, or Custom (any W:H).
- **Background:** white, black or light grey.

### Appearance

- **Round corners:** from square, through rounded corners and pills, to circles at the maximum.
- **Spacing:** the gap between photos and around the edge.
- **Photo border:** none, white, black or grey, with **Thickness**, **Gap** (background showing
  between the border and the photo) and **Opacity**.

### Working on the canvas

| Action | How |
| --- | --- |
| Swap two photos | **Left-drag** a photo onto another. The target is outlined in blue; drop elsewhere to cancel. |
| Zoom a photo inside its tile | **Scroll** over it. |
| Move (pan) a photo inside its tile | **Shift + left-drag**, or drag with the **middle button** (mouse wheel). |
| Reset zoom and position | **Double-click** the photo. |
| Rotate, replace or remove a photo | **Right-click** the photo → Rotate Right / Rotate Left / Reset Zoom / Position / Replace Photo… / Remove. |
| Put a photo on top (Overlap) | **Right-click** → **Bring to Front**. |
| Zoom the preview | The **magnifier − / slider / magnifier +** bar under the preview (bottom right), up to 600%, or **Ctrl+scroll** (zooms around the mouse). Scrollbars move around the zoomed collage; **Fit** returns to the whole collage. |
| Undo / redo | **Ctrl+Z** / **Ctrl+Shift+Z** (or Ctrl+Y), or the Undo / Redo buttons. |
| Restore default settings | **Reset**. |

Panning only has an effect where part of the photo is hidden: in Fill mode, or after zooming in.

## Exporting

**Create Collage…** opens the export dialog:

- **Format:** JPEG (quality 60–100) or PNG.
- **Size:** the long edge of the image; the other side follows from the collage's aspect ratio
  and orientation. Choose:
  - the canvas paper size at the chosen DPI (for example *A1 at 300 DPI* = 9933 × 7016 px),
  - a preset: 12000, 8000, 6000, 3840 (4K), 2048, 1920 (Full HD) or 1280 px,
  - a custom long edge in pixels,
  - a number of megapixels,
  - a print size (long side in cm or inches) at the chosen DPI.
- **Resolution (DPI):** shown for the paper and print sizes, where it decides the pixel size
  (pixels = size × DPI). It is written into the file so printing software uses the right physical
  size. With the pixel-based sizes the file records 300 DPI.

The dialog shows the final size in pixels and megapixels and the print size, and warns when a
photo would be enlarged beyond its own resolution or when the image is very large.

Examples: 3:2 landscape at 6000 px gives 6000 × 4000; 4:3 portrait at 6000 px gives
4500 × 6000; A4 portrait at 300 DPI gives 2480 × 3508.

What you see is what you get: spacing, borders and corners scale with the export size, zoom and
pan are kept, and every photo is read again from its original file at full resolution (never
from the preview).

## Projects

**Save Project…** writes an editable `.collage.json` (photo paths, layout, settings, zoom and
pan). The export dialog can also save one next to the image. Reopen it with **Open Project…**,
by dropping it on the window, or by passing it on the command line. Photos are referenced by
path; a photo that has moved is marked with a red **!**.

## Sharing the app

`collage.exe` is self-contained: it needs only DLLs that come with Windows (the C runtime is
linked in), installs nothing, and keeps its settings in `%APPDATA%\Collage`. To pass it on:

- zip it or use a file-sharing link, since email often blocks `.exe` attachments;
- the app is not code-signed, so Windows SmartScreen may show *"Windows protected your PC"* on
  first launch: click **More info → Run anyway**.

It draws with OpenGL, which normal PCs have; it may not start on a remote desktop or virtual
machine without a graphics card.

## Building from source

Requires Rust (stable, MSVC toolchain) and the Visual Studio C++ build tools.

```powershell
cargo run --release                      # start the app
cargo run --release -- "C:\Photos\Trip"  # start with a folder
cargo test                               # run the tests
```

The executable is written to `target-dir` set in `.cargo/config.toml`, currently
`C:\GBW_MyPrograms\rust-target\release\collage.exe`. That folder suits a PC where programs may
only run from `C:\GBW_MyPrograms`; change or remove the setting elsewhere.

### Code layout

| File | Role |
| --- | --- |
| `src/model.rs` | Project, photos, options and their defaults |
| `src/arrangement.rs`, `src/layout.rs`, `src/smart_mosaic.rs`, `src/rng.rs` | Grid, Mosaic and Smart AI layouts (ported from PIC) |
| `src/geometry.rs` | Tile, crop, corner and border geometry shared by preview and export |
| `src/imaging.rs` | Decoding with EXIF orientation, previews, folder scanning, the visual-interest score |
| `src/render.rs`, `src/export.rs` | Full-resolution rendering, export sizes, JPEG / PNG with DPI |
| `src/history.rs` | Undo / redo |
| `src/app.rs` | The window (egui) |

Built with [egui / eframe](https://github.com/emilk/egui), [image](https://github.com/image-rs/image),
[fast_image_resize](https://github.com/Cykooz/fast_image_resize), [rayon](https://github.com/rayon-rs/rayon)
and [rfd](https://github.com/PolyMeilex/rfd).

Developer aids: setting `COLLAGE_SCREENSHOT=out.png` makes the app save a screenshot of its window
once the photos are loaded, then exit (`COLLAGE_SCREENSHOT_EXPORT=1` opens the export dialog first,
`COLLAGE_SCREENSHOT_ZOOM=2` starts with the preview zoomed). `COLLAGE_TEST_PROJECT=p.collage.json
COLLAGE_TEST_OUT=out.png cargo test --release render_project -- --ignored` exports a saved project
at 3000 px without the window.

## Credits

This app follows the collage editor of **PIC**: <https://github.com/froggy744/PIC>,
Copyright (c) 2026 PIC contributors, released under the MIT License.

From PIC come the editor's design and interaction (settings panel, drag-to-swap, right-click
menu, undo behaviour, export flow) and the layout algorithms, which are ported to this code
base: the grid and guillotine-tree arrangements, the Mosaic splitter, the Smart AI search and
scoring, the canvas choice, and the visual-interest score. PIC's licence text is reproduced in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

What this app adds: a Windows build that needs no installation, the Overlap layout (tilted,
overlapping photos with shadows), adding a whole folder, zoom and
pan inside each tile, Replace Photo, A2 and A1 formats, export at custom pixel, megapixel, print
or paper sizes with the DPI written into the file, upscale warnings, and saving / reopening
projects as files.

## License

Released under the [MIT License](LICENSE), Copyright (c) 2026 Benjamin Pavie. The parts ported
from PIC remain under PIC's MIT licence (see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)).
