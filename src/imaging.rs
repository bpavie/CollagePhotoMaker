//! Decoding photos (with EXIF orientation), preview thumbnails, folder scanning and the
//! "visual interest" score used by the Smart AI layout.

use std::path::{Path, PathBuf};

use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};

/// Long edge of the preview texture.
pub const PREVIEW_SIZE: u32 = 1280;

pub const IMAGE_EXTENSIONS: [&str; 9] = ["jpg", "jpeg", "png", "webp", "tif", "tiff", "bmp", "gif", "jfif"];

pub struct LoadedPhoto {
    pub width: u32,
    pub height: u32,
    pub preview: RgbaImage,
    pub visual_weight: f32,
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Images directly inside `folder`, sorted by file name.
pub fn images_in_folder(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && is_image(p))
        .collect();
    paths.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    Ok(paths)
}

/// Decode a photo at full resolution, upright according to its EXIF orientation.
pub fn decode_oriented(path: &Path) -> Result<DynamicImage, String> {
    let mut reader = ImageReader::open(path).map_err(|e| e.to_string())?;
    reader.no_limits();
    let reader = reader.with_guessed_format().map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().ok();
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image)
}

pub fn load_photo(path: &Path) -> Result<LoadedPhoto, String> {
    let image = decode_oriented(path)?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 {
        return Err("empty image".into());
    }
    let preview = if width.max(height) > PREVIEW_SIZE {
        image.resize(PREVIEW_SIZE, PREVIEW_SIZE, image::imageops::FilterType::Triangle)
    } else {
        image
    };
    let preview = preview.to_rgba8();
    let small = image::imageops::thumbnail(&preview, 320.min(preview.width()), 320.min(preview.height()));
    Ok(LoadedPhoto { width, height, visual_weight: visual_interest(&small), preview })
}

/// Hand-made interest score in 0.2..1.0 from contrast, detail, colour, centred detail and
/// exposure (same formula as PIC). Busier, more colourful photos get larger tiles.
pub fn visual_interest(image: &RgbaImage) -> f32 {
    let (w, h) = image.dimensions();
    if w < 2 || h < 2 {
        return 0.5;
    }
    let step = (w.max(h) / 96).max(1);
    let luma = |x: u32, y: u32| {
        let p = image.get_pixel(x, y).0;
        (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0
    };
    let (mut n, mut sum, mut sum2, mut sat) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut edge_n, mut edge, mut centre_n, mut centre_edge) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let p = image.get_pixel(x, y).0;
            let l = luma(x, y);
            n += 1.0;
            sum += l;
            sum2 += l * l;
            let (mx, mn) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
            sat += (mx - mn) as f32 / 255.0;
            if x >= step && y >= step {
                let e = (l - luma(x - step, y)).abs() + (l - luma(x, y - step)).abs();
                edge += e;
                edge_n += 1.0;
                if 4 * x >= w && 4 * x <= 3 * w && 4 * y >= h && 4 * y <= 3 * h {
                    centre_edge += e;
                    centre_n += 1.0;
                }
            }
            x += step;
        }
        y += step;
    }
    if n == 0.0 {
        return 0.5;
    }
    let mean = sum / n;
    let contrast = ((sum2 / n - mean * mean).max(0.0).sqrt() / 0.24).min(1.0);
    let colour = (sat / n / 0.45).min(1.0);
    let edge_mean = if edge_n > 0.0 { edge / edge_n } else { 0.0 };
    let detail = (edge_mean / 0.34).min(1.0);
    let centre_mean = if centre_n > 0.0 { centre_edge / centre_n } else { 0.0 };
    let centred = (centre_mean / (detail * 0.34).max(0.001)).min(1.5) / 1.5;
    let exposure = 1.0 - ((mean - 0.52).abs() / 0.52).min(1.0) * 0.45;
    (0.18 + contrast * 0.25 + detail * 0.30 + colour * 0.14 + centred * 0.08 + exposure * 0.05).clamp(0.2, 1.0)
}
