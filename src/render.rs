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

fn blend(dst: &mut [u8], src: [u8; 3], alpha: f32) {
    for c in 0..3 {
        dst[c] = (dst[c] as f32 * (1.0 - alpha) + src[c] as f32 * alpha).round() as u8;
    }
}

fn composite(canvas: &mut RgbaImage, tile: &Tile) {
    let (width, height) = canvas.dimensions();
    let g = tile.geom;
    let frame = g.frame;
    let xs = (frame.x.floor().max(0.0) as u32).min(width);
    let xe = ((frame.x + frame.w).ceil().max(0.0) as u32).min(width);
    let ys = (frame.y.floor().max(0.0) as u32).min(height);
    let ye = ((frame.y + frame.h).ceil().max(0.0) as u32).min(height);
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
                if let Some(image) = &tile.image {
                    let a = rounded_rect_coverage(g.photo, g.photo_radius, px, py);
                    if a > 0.0 {
                        let tx = (x as i64 - tile.x0).clamp(0, image.width() as i64 - 1) as u32;
                        let ty = (y as i64 - tile.y0).clamp(0, image.height() as i64 - 1) as u32;
                        let s = image.get_pixel(tx, ty).0;
                        blend(pixel, [s[0], s[1], s[2]], a);
                    }
                }
                if let Some(border) = g.border {
                    let outer = rounded_rect_coverage(frame, g.radius, px, py);
                    let inner = rounded_rect_coverage(frame.inset(border.width), (g.radius - border.width).max(0.0), px, py);
                    let ring = (outer - inner).max(0.0) * border.opacity;
                    if ring > 0.0 {
                        blend(pixel, border.rgb, ring);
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
        let out = dir.join("out.jpg");
        crate::export::save_image(&image, &out, crate::export::ExportFormat::Jpeg, 92, 300).unwrap();
        assert_eq!(image::image_dimensions(&out).unwrap(), (w, h));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
