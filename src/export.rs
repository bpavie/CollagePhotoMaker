//! Export settings: output size (the collage's ratio and orientation are always kept),
//! format, and writing the file with its DPI.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::geometry::{crop_rect, tile_geometry};
use crate::model::CollageProject;

pub const MIN_EDGE: u32 = 256;
pub const DEFAULT_DPI: u32 = 300;
pub const MAX_EDGE: u32 = 30_000;
/// Above this many megapixels the export needs several GB of memory.
pub const LARGE_MEGAPIXELS: f64 = 250.0;

pub const PRESETS: [(&str, u32); 7] = [
    ("12K (12000 px)", 12_000),
    ("Large print (8000 px)", 8_000),
    ("Print (6000 px)", 6_000),
    ("4K (3840 px)", 3_840),
    ("2048 px", 2_048),
    ("Full HD (1920 px)", 1_920),
    ("HD (1280 px)", 1_280),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    Jpeg,
    Png,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Jpeg => "jpg",
            ExportFormat::Png => "png",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum SizeChoice {
    /// The canvas paper size (A4, Letter, ...) at the chosen DPI.
    Paper,
    /// Long edge in pixels.
    Preset(u32),
    LongEdge,
    Megapixels,
    PrintSize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintUnit {
    Cm,
    Inch,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportSettings {
    pub format: ExportFormat,
    pub jpeg_quality: u8,
    pub size: SizeChoice,
    pub long_edge: u32,
    pub megapixels: f32,
    /// Long side of the print, in `print_unit`.
    pub print_long: f32,
    pub print_unit: PrintUnit,
    pub dpi: u32,
    pub save_project: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Jpeg,
            jpeg_quality: 92,
            size: SizeChoice::Preset(6_000),
            long_edge: 6_000,
            megapixels: 24.0,
            print_long: 30.0,
            print_unit: PrintUnit::Cm,
            dpi: DEFAULT_DPI,
            save_project: true,
        }
    }
}

impl ExportSettings {
    pub fn size_label(&self, project: &CollageProject) -> String {
        match self.size {
            SizeChoice::Paper => match project.aspect.paper_inches() {
                Some(_) => format!("{} at {} DPI", project.aspect.short_name(), self.dpi),
                None => "Paper size".into(),
            },
            SizeChoice::Preset(px) => PRESETS
                .iter()
                .find(|(_, p)| *p == px)
                .map(|(l, _)| l.to_string())
                .unwrap_or_else(|| format!("{px} px")),
            SizeChoice::LongEdge => "Custom long edge…".into(),
            SizeChoice::Megapixels => "Megapixels…".into(),
            SizeChoice::PrintSize => "Print size…".into(),
        }
    }

    /// Whether the DPI setting decides the pixel size (paper and print sizes).
    pub fn uses_dpi(&self) -> bool {
        matches!(self.size, SizeChoice::Paper | SizeChoice::PrintSize)
    }

    /// DPI written into the file: the chosen DPI for paper and print sizes, otherwise the
    /// usual print default (the pixel size was set directly).
    pub fn file_dpi(&self) -> u32 {
        if self.uses_dpi() {
            self.dpi
        } else {
            DEFAULT_DPI
        }
    }

    /// Long edge in pixels for the current choice.
    pub fn long_edge_px(&self, project: &CollageProject) -> u32 {
        let ratio = project.effective_aspect_ratio();
        let r = ratio.max(1.0 / ratio) as f64;
        let px = match self.size {
            SizeChoice::Paper => match project.aspect.paper_inches() {
                Some((long, _)) => (long as f64 * self.dpi as f64).round(),
                None => 3_840.0,
            },
            SizeChoice::Preset(px) => px as f64,
            SizeChoice::LongEdge => self.long_edge as f64,
            SizeChoice::Megapixels => (self.megapixels.max(0.01) as f64 * 1e6 * r).sqrt().round(),
            SizeChoice::PrintSize => {
                let inches = match self.print_unit {
                    PrintUnit::Cm => self.print_long as f64 / 2.54,
                    PrintUnit::Inch => self.print_long as f64,
                };
                (inches * self.dpi as f64).round()
            }
        };
        (px as u32).clamp(MIN_EDGE, MAX_EDGE)
    }

    /// Output width × height: the long edge from the settings, the short edge from the
    /// collage's aspect ratio and orientation.
    pub fn dimensions(&self, project: &CollageProject) -> (u32, u32) {
        dimensions_for(project.effective_aspect_ratio(), self.long_edge_px(project))
    }
}

pub fn dimensions_for(ratio: f32, long_edge: u32) -> (u32, u32) {
    let long = long_edge as f64;
    let ratio = ratio as f64;
    if ratio >= 1.0 {
        (long_edge, ((long / ratio).round() as u32).max(1))
    } else {
        (((long * ratio).round() as u32).max(1), long_edge)
    }
}

/// Photos that would be enlarged beyond their native resolution: (count, worst factor).
pub fn upscale_report(project: &CollageProject, width: u32, height: u32) -> (usize, f32) {
    let mut count = 0;
    let mut worst = 1.0f32;
    for item in &project.items {
        let geom = tile_geometry(project, item, width as f32, height as f32);
        let (sw, sh) = item.shown_size();
        let crop = crop_rect(sw, sh, geom.photo.w, geom.photo.h, item.zoom, item.pan_x, item.pan_y);
        let factor = geom.photo.w / crop.w.max(1.0);
        if factor > 1.05 {
            count += 1;
            worst = worst.max(factor);
        }
    }
    (count, worst)
}

pub fn save_image(image: &RgbaImage, path: &Path, format: ExportFormat, quality: u8, dpi: u32) -> Result<(), String> {
    let rgb = image::DynamicImage::ImageRgba8(image.clone()).into_rgb8();
    let (w, h) = rgb.dimensions();
    let file = BufWriter::new(File::create(path).map_err(|e| format!("Cannot create {}: {e}", path.display()))?);
    match format {
        ExportFormat::Jpeg => {
            use image::codecs::jpeg::{JpegEncoder, PixelDensity};
            let mut encoder = JpegEncoder::new_with_quality(file, quality.clamp(60, 100));
            encoder.set_pixel_density(PixelDensity::dpi(dpi.clamp(1, u16::MAX as u32) as u16));
            encoder.encode(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())
        }
        ExportFormat::Png => {
            let mut encoder = png::Encoder::new(file, w, h);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let per_metre = (dpi as f64 / 0.0254).round() as u32;
            encoder.set_pixel_dims(Some(png::PixelDimensions { xppu: per_metre, yppu: per_metre, unit: png::Unit::Meter }));
            let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
            writer.write_image_data(rgb.as_raw()).map_err(|e| e.to_string())?;
            writer.finish().map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AspectRatio, Orientation};

    fn project(aspect: AspectRatio, orientation: Orientation) -> CollageProject {
        CollageProject { aspect, orientation, ..CollageProject::default() }
    }

    #[test]
    fn size_keeps_ratio_and_orientation() {
        let mut s = ExportSettings { size: SizeChoice::Preset(6000), ..Default::default() };
        assert_eq!(s.dimensions(&project(AspectRatio::ThreeTwo, Orientation::Landscape)), (6000, 4000));
        assert_eq!(s.dimensions(&project(AspectRatio::ThreeTwo, Orientation::Portrait)), (4000, 6000));
        assert_eq!(s.dimensions(&project(AspectRatio::FourThree, Orientation::Landscape)), (6000, 4500));
        s.size = SizeChoice::Megapixels;
        s.megapixels = 24.0;
        let (w, h) = s.dimensions(&project(AspectRatio::ThreeTwo, Orientation::Landscape));
        assert_eq!((w, h), (6000, 4000));
    }

    #[test]
    fn dpi_only_matters_for_paper_and_print_sizes() {
        let p = project(AspectRatio::A4, Orientation::Portrait);
        let mut s = ExportSettings { size: SizeChoice::Preset(6000), dpi: 150, ..Default::default() };
        assert_eq!(s.dimensions(&p), (4242, 6000));
        assert_eq!(s.file_dpi(), 300, "pixel modes write the default DPI");
        s.size = SizeChoice::Paper;
        assert_eq!(s.dimensions(&p), (1240, 1754));
        assert_eq!(s.file_dpi(), 150);
    }

    #[test]
    fn paper_and_print_sizes() {
        let s = ExportSettings { size: SizeChoice::Paper, dpi: 300, ..Default::default() };
        assert_eq!(s.dimensions(&project(AspectRatio::A4, Orientation::Portrait)), (2480, 3508));
        assert_eq!(s.dimensions(&project(AspectRatio::A2, Orientation::Portrait)), (4961, 7016));
        assert_eq!(s.dimensions(&project(AspectRatio::A1, Orientation::Landscape)), (9933, 7016));
        let s = ExportSettings { size: SizeChoice::PrintSize, print_long: 10.0, print_unit: PrintUnit::Inch, dpi: 300, ..Default::default() };
        assert_eq!(s.dimensions(&project(AspectRatio::Square, Orientation::Landscape)), (3000, 3000));
    }
}
