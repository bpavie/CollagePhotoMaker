//! Full-resolution rendering of the collage for export. Each photo is decoded from the
//! original file (never from the preview), cropped, resized with Lanczos3 and composited
//! with anti-aliased rounded corners and borders.

use std::sync::atomic::{AtomicUsize, Ordering};

use fast_image_resize as fr;
use image::{Rgba, RgbaImage};
use rayon::prelude::*;

use crate::geometry::{crop_rect, rounded_rect_coverage, tile_geometry, TileGeometry};
use crate::imaging::decode_oriented;
use crate::model::CollageProject;

/// Photos decoded at the same time (bounds memory use with very large originals).
const EXPORT_WORKERS: usize = 3;

struct Tile {
    geom: TileGeometry,
    x0: i64,
    y0: i64,
    image: Option<RgbaImage>,
}

pub fn render_collage(project: &CollageProject, width: u32, height: u32, progress: &AtomicUsize) -> Result<RgbaImage, String> {
    let (cw, ch) = (width as f32, height as f32);
    let pool = rayon::ThreadPoolBuilder::new().num_threads(EXPORT_WORKERS).build().map_err(|e| e.to_string())?;
    let mut order: Vec<usize> = (0..project.items.len()).collect();
    order.sort_by_key(|&i| project.items[i].z);

    let tiles: Vec<Result<Tile, String>> = pool.install(|| {
        order
            .par_iter()
            .map(|&i| {
                let item = &project.items[i];
                let tile = render_tile(project, i, cw, ch).map_err(|e| {
                    let name = item.photo.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    format!("{name}: {e}")
                });
                progress.fetch_add(1, Ordering::Relaxed);
                tile
            })
            .collect()
    });
    let errors: Vec<String> = tiles.iter().filter_map(|t| t.as_ref().err().cloned()).collect();
    if !errors.is_empty() {
        return Err(format!("These photos could not be read:\n{}", errors.join("\n")));
    }

    let [r, g, b] = project.background.rgb();
    let mut canvas = RgbaImage::from_pixel(width, height, Rgba([r, g, b, 255]));
    for tile in tiles.into_iter().flatten() {
        composite(&mut canvas, &tile);
    }
    Ok(canvas)
}

fn render_tile(project: &CollageProject, index: usize, cw: f32, ch: f32) -> Result<Tile, String> {
    let item = &project.items[index];
    let geom = tile_geometry(project, item, cw, ch);
    let photo = geom.photo;
    let x0 = photo.x.floor();
    let y0 = photo.y.floor();
    let dw = ((photo.x + photo.w).ceil() - x0).max(1.0) as u32;
    let dh = ((photo.y + photo.h).ceil() - y0).max(1.0) as u32;
    if photo.w < 0.5 || photo.h < 0.5 {
        return Ok(Tile { geom, x0: x0 as i64, y0: y0 as i64, image: None });
    }

    let decoded = decode_oriented(&item.photo.path)?;
    let source = match item.quarter_turns() {
        1 => decoded.rotate90(),
        2 => decoded.rotate180(),
        3 => decoded.rotate270(),
        _ => decoded,
    }
    .to_rgba8();
    let (sw, sh) = (source.width() as f32, source.height() as f32);
    let crop = crop_rect(sw, sh, photo.w, photo.h, item.zoom, item.pan_x, item.pan_y);
    // Grow the crop to cover the whole-pixel destination box.
    let (sx, sy) = (crop.w / photo.w, crop.h / photo.h);
    let left = (crop.x - (photo.x - x0) * sx).max(0.0);
    let top = (crop.y - (photo.y - y0) * sy).max(0.0);
    let cw_src = (dw as f32 * sx).min(sw - left);
    let ch_src = (dh as f32 * sy).min(sh - top);

    let src = fr::images::ImageRef::new(source.width(), source.height(), source.as_raw(), fr::PixelType::U8x4)
        .map_err(|e| e.to_string())?;
    let mut dst = fr::images::Image::new(dw, dh, fr::PixelType::U8x4);
    let options = fr::ResizeOptions::new()
        .resize_alg(fr::ResizeAlg::Convolution(fr::FilterType::Lanczos3))
        .crop(left as f64, top as f64, cw_src as f64, ch_src as f64)
        .use_alpha(false);
    fr::Resizer::new().resize(&src, &mut dst, &options).map_err(|e| e.to_string())?;
    let image = RgbaImage::from_raw(dw, dh, dst.into_vec()).ok_or("resize failed")?;
    Ok(Tile { geom, x0: x0 as i64, y0: y0 as i64, image: Some(image) })
}

/// Bilinear sample at continuous pixel coordinates (pixel centres at +0.5).
fn sample(image: &RgbaImage, fx: f32, fy: f32) -> [f32; 3] {
    let (w, h) = (image.width() as i64, image.height() as i64);
    let (x, y) = (fx - 0.5, fy - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (tx, ty) = (x - x0, y - y0);
    let px = |xi: i64, yi: i64| image.get_pixel(xi.clamp(0, w - 1) as u32, yi.clamp(0, h - 1) as u32).0;
    let (xi, yi) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (px(xi, yi), px(xi + 1, yi), px(xi, yi + 1), px(xi + 1, yi + 1));
    let mut out = [0.0; 3];
    for k in 0..3 {
        let top = a[k] as f32 * (1.0 - tx) + b[k] as f32 * tx;
        let bottom = c[k] as f32 * (1.0 - tx) + d[k] as f32 * tx;
        out[k] = top * (1.0 - ty) + bottom * ty;
    }
    out
}

fn blend_f(dst: &mut [u8], src: [f32; 3], alpha: f32) {
    for c in 0..3 {
        dst[c] = (dst[c] as f32 * (1.0 - alpha) + src[c] * alpha).round().clamp(0.0, 255.0) as u8;
    }
}

fn composite(canvas: &mut RgbaImage, tile: &Tile) {
    let (width, height) = canvas.dimensions();
    let g = tile.geom;
    let frame = g.frame;
    let bounds = g.paint_bounds();
    let xs = (bounds.x.floor().max(0.0) as u32).min(width);
    let xe = ((bounds.x + bounds.w).ceil().max(0.0) as u32).min(width);
    let ys = (bounds.y.floor().max(0.0) as u32).min(height);
    let ye = ((bounds.y + bounds.h).ceil().max(0.0) as u32).min(height);
    if xs >= xe || ys >= ye {
        return;
    }
    let row_bytes = width as usize * 4;
    canvas
        .as_mut()
        .par_chunks_mut(row_bytes)
        .enumerate()
        .skip(ys as usize)
        .take((ye - ys) as usize)
        .for_each(|(y, row)| {
            let py = y as f32 + 0.5;
            for x in xs..xe {
                let px = x as f32 + 0.5;
                let pixel = &mut row[x as usize * 4..x as usize * 4 + 4];
                if g.shadow.is_some() {
                    let a = g.shadow_alpha(px, py);
                    if a > 0.0 {
                        blend_f(pixel, [0.0; 3], a);
                    }
                }
                let (lx, ly) = g.to_local(px, py);
                if let Some(image) = &tile.image {
                    let a = rounded_rect_coverage(g.photo, g.photo_radius, lx, ly);
                    if a > 0.0 {
                        let s = sample(image, lx - tile.x0 as f32, ly - tile.y0 as f32);
                        blend_f(pixel, s, a);
                    }
                }
                if let Some(border) = g.border {
                    let outer = rounded_rect_coverage(frame, g.radius, lx, ly);
                    let inner = rounded_rect_coverage(frame.inset(border.width), (g.radius - border.width).max(0.0), lx, ly);
                    let ring = (outer - inner).max(0.0) * border.opacity;
                    if ring > 0.0 {
                        let [r, gg, b] = border.rgb;
                        blend_f(pixel, [r as f32, gg as f32, b as f32], ring);
                    }
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::imaging;
    use crate::model::{AspectRatio, CollageItem, CollagePhoto, LayoutKind, Orientation, PhotoBorder};

    /// Writes coloured test photos, lays them out and exports at a large size.
    #[test]
    fn export_renders_every_photo_at_the_requested_size() {
        let dir = std::env::temp_dir().join(format!("collage-render-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let colours = [[220u8, 30, 30], [30, 160, 40], [40, 60, 220], [230, 200, 20], [150, 40, 180]];
        let sizes = [(3000u32, 2000u32), (2000, 3000), (2400, 2400), (4000, 2250), (1800, 2700)];
        for (i, (c, (w, h))) in colours.iter().zip(sizes).enumerate() {
            let img = RgbaImage::from_pixel(w, h, Rgba([c[0], c[1], c[2], 255]));
            img.save(dir.join(format!("photo-{i}.png"))).unwrap();
        }
        let paths = imaging::images_in_folder(&dir).unwrap();
        assert_eq!(paths.len(), 5);

        let mut project = CollageProject {
            aspect: AspectRatio::ThreeTwo,
            orientation: Orientation::Landscape,
            layout: LayoutKind::SmartMosaic,
            border: PhotoBorder::White,
            border_width: 0.01,
            corner_radius: 0.1,
            ..CollageProject::default()
        };
        for (i, path) in paths.iter().enumerate() {
            let loaded = imaging::load_photo(path).unwrap();
            project.items.push(CollageItem::new(CollagePhoto {
                id: i as u64,
                path: path.clone(),
                width: loaded.width,
                height: loaded.height,
                aspect_ratio: loaded.width as f32 / loaded.height as f32,
                visual_weight: loaded.visual_weight,
            }));
        }
        project.relayout();

        let progress = AtomicUsize::new(0);
        let (w, h) = (6000, 4000);
        let image = render_collage(&project, w, h, &progress).unwrap();
        assert_eq!(image.dimensions(), (w, h));
        assert_eq!(progress.load(Ordering::Relaxed), 5);
        for (i, item) in project.items.iter().enumerate() {
            let g = crate::geometry::tile_geometry(&project, item, w as f32, h as f32);
            let centre = image.get_pixel((g.photo.x + g.photo.w / 2.0) as u32, (g.photo.y + g.photo.h / 2.0) as u32).0;
            let expected = colours[i];
            for c in 0..3 {
                assert!((centre[c] as i32 - expected[c] as i32).abs() <= 2, "photo {i} not drawn at its tile centre");
            }
        }
        // Overlap layout: the photo on top must show at its centre, tilted tiles included.
        project.layout = LayoutKind::Overlap;
        project.relayout();
        let image = render_collage(&project, w, h, &AtomicUsize::new(0)).unwrap();
        let top = (0..project.items.len()).max_by_key(|&i| project.items[i].z).unwrap();
        let g = crate::geometry::tile_geometry(&project, &project.items[top], w as f32, h as f32);
        assert!(g.angle != 0.0 && g.shadow.is_some());
        let (cx, cy) = g.to_canvas(g.photo.x + g.photo.w / 2.0, g.photo.y + g.photo.h / 2.0);
        let centre = image.get_pixel(cx as u32, cy as u32).0;
        for c in 0..3 {
            assert!((centre[c] as i32 - colours[top][c] as i32).abs() <= 3, "top photo not drawn on top");
        }

        let out = dir.join("out.jpg");
        crate::export::save_image(&image, &out, crate::export::ExportFormat::Jpeg, 92, 300).unwrap();
        assert_eq!(image::image_dimensions(&out).unwrap(), (w, h));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod dev {
    /// Developer aid: `COLLAGE_TEST_PROJECT=p.collage.json COLLAGE_TEST_OUT=out.png
    /// cargo test --release render_project -- --ignored` exports a saved project at 3000 px.
    #[test]
    #[ignore]
    fn render_project() {
        let (Some(project), Some(out)) = (std::env::var_os("COLLAGE_TEST_PROJECT"), std::env::var_os("COLLAGE_TEST_OUT")) else { return };
        let text = std::fs::read_to_string(project).unwrap();
        let mut project: crate::model::CollageProject = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
        if project.arrangement.is_none() {
            project.relayout();
        }
        let (w, h) = crate::export::dimensions_for(project.effective_aspect_ratio(), 3000);
        let image = super::render_collage(&project, w, h, &std::sync::atomic::AtomicUsize::new(0)).unwrap();
        image.save(out).unwrap();
    }
}
