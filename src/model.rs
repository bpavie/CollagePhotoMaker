//! Collage project model. The option set, defaults and ranges follow the collage editor of
//! PIC (https://github.com/froggy744/PIC, MIT licence).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::arrangement::Arrangement;
use crate::layout;

pub const MIN_BORDER_WIDTH: f32 = 0.001;
pub const MAX_BORDER_WIDTH: f32 = 0.04;
pub const MIN_BORDER_OPACITY: f32 = 0.1;
pub const MAX_BORDER_GAP: f32 = 0.03;
pub const MAX_SPACING: f32 = 0.08;
pub const DEFAULT_SPACING: f32 = 0.018;
pub const MAX_CORNER_RADIUS: f32 = 0.5;
pub const MAX_ZOOM: f32 = 8.0;
pub const MAX_OVERLAP: f32 = 0.3;
pub const DEFAULT_OVERLAP: f32 = 0.12;
pub const MAX_TILT: f32 = 15.0;
pub const DEFAULT_TILT: f32 = 6.0;
pub const PROJECT_VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    Square,
    FourThree,
    ThreeTwo,
    SixteenNine,
    A5,
    A4,
    A3,
    A2,
    A1,
    UsLetter,
    UsLegal,
    UsTabloid,
    Custom,
}

impl AspectRatio {
    pub const CHOICES: [AspectRatio; 13] = [
        AspectRatio::Square,
        AspectRatio::FourThree,
        AspectRatio::ThreeTwo,
        AspectRatio::SixteenNine,
        AspectRatio::A5,
        AspectRatio::A4,
        AspectRatio::A3,
        AspectRatio::A2,
        AspectRatio::A1,
        AspectRatio::UsLetter,
        AspectRatio::UsLegal,
        AspectRatio::UsTabloid,
        AspectRatio::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AspectRatio::Square => "Square 1:1",
            AspectRatio::FourThree => "4:3",
            AspectRatio::ThreeTwo => "3:2",
            AspectRatio::SixteenNine => "16:9",
            AspectRatio::A5 => "A5 (148 × 210 mm)",
            AspectRatio::A4 => "A4 (210 × 297 mm)",
            AspectRatio::A3 => "A3 (297 × 420 mm)",
            AspectRatio::A2 => "A2 (420 × 594 mm)",
            AspectRatio::A1 => "A1 (594 × 841 mm)",
            AspectRatio::UsLetter => "US Letter (8.5 × 11 in)",
            AspectRatio::UsLegal => "US Legal (8.5 × 14 in)",
            AspectRatio::UsTabloid => "US Tabloid (11 × 17 in)",
            AspectRatio::Custom => "Custom",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            AspectRatio::Square => "1:1",
            AspectRatio::FourThree => "4:3",
            AspectRatio::ThreeTwo => "3:2",
            AspectRatio::SixteenNine => "16:9",
            AspectRatio::A5 => "A5",
            AspectRatio::A4 => "A4",
            AspectRatio::A3 => "A3",
            AspectRatio::A2 => "A2",
            AspectRatio::A1 => "A1",
            AspectRatio::UsLetter => "US Letter",
            AspectRatio::UsLegal => "US Legal",
            AspectRatio::UsTabloid => "US Tabloid",
            AspectRatio::Custom => "Custom",
        }
    }

    /// Long side divided by short side. `Custom` is resolved by the project.
    pub fn value(self) -> f32 {
        match self {
            AspectRatio::Square => 1.0,
            AspectRatio::FourThree => 4.0 / 3.0,
            AspectRatio::ThreeTwo => 1.5,
            AspectRatio::SixteenNine => 16.0 / 9.0,
            AspectRatio::A5 => 210.0 / 148.0,
            AspectRatio::A4 => 297.0 / 210.0,
            AspectRatio::A3 => 420.0 / 297.0,
            AspectRatio::A2 => 594.0 / 420.0,
            AspectRatio::A1 => 841.0 / 594.0,
            AspectRatio::UsLetter => 11.0 / 8.5,
            AspectRatio::UsLegal => 14.0 / 8.5,
            AspectRatio::UsTabloid => 17.0 / 11.0,
            AspectRatio::Custom => 1.0,
        }
    }

    /// Paper size as (long, short) in inches, for paper formats.
    pub fn paper_inches(self) -> Option<(f32, f32)> {
        const MM: f32 = 1.0 / 25.4;
        match self {
            AspectRatio::A5 => Some((210.0 * MM, 148.0 * MM)),
            AspectRatio::A4 => Some((297.0 * MM, 210.0 * MM)),
            AspectRatio::A3 => Some((420.0 * MM, 297.0 * MM)),
            AspectRatio::A2 => Some((594.0 * MM, 420.0 * MM)),
            AspectRatio::A1 => Some((841.0 * MM, 594.0 * MM)),
            AspectRatio::UsLetter => Some((11.0, 8.5)),
            AspectRatio::UsLegal => Some((14.0, 8.5)),
            AspectRatio::UsTabloid => Some((17.0, 11.0)),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Orientation {
    Landscape,
    Portrait,
}

impl Orientation {
    pub fn label(self) -> &'static str {
        match self {
            Orientation::Landscape => "landscape",
            Orientation::Portrait => "portrait",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Background {
    White,
    Black,
    LightGray,
}

impl Background {
    pub fn rgb(self) -> [u8; 3] {
        match self {
            Background::White => [255, 255, 255],
            Background::Black => [0, 0, 0],
            Background::LightGray => [238, 238, 238],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhotoBorder {
    None,
    White,
    Black,
    Grey,
}

impl PhotoBorder {
    pub fn rgb(self) -> Option<[u8; 3]> {
        match self {
            PhotoBorder::None => None,
            PhotoBorder::White => Some([255, 255, 255]),
            PhotoBorder::Black => Some([0, 0, 0]),
            PhotoBorder::Grey => Some([136, 136, 136]),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutKind {
    Mosaic,
    SmartMosaic,
    Grid,
    /// Photos slightly enlarged so they overlap, each tilted a little, with shadows.
    Overlap,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollagePhoto {
    pub id: u64,
    pub path: PathBuf,
    /// Pixel size after EXIF orientation.
    pub width: u32,
    pub height: u32,
    pub aspect_ratio: f32,
    /// 0.2..1.0 "visual interest" used by the Smart AI layout.
    pub visual_weight: f32,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollageItem {
    pub photo: CollagePhoto,
    /// Tile rectangle, normalised 0..1 on both canvas axes.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// Clockwise rotation in degrees (multiples of 90).
    pub rotation: f32,
    pub z: usize,
    /// Zoom inside the tile (1 = photo just covers its tile).
    #[serde(default = "one")]
    pub zoom: f32,
    /// Crop position inside the tile, -1..1 per axis (0 = centred).
    #[serde(default)]
    pub pan_x: f32,
    #[serde(default)]
    pub pan_y: f32,
    /// Free tilt in degrees (Overlap layout only; set by the layout).
    #[serde(default)]
    pub tilt: f32,
}

impl CollageItem {
    pub fn new(photo: CollagePhoto) -> Self {
        Self { photo, x: 0.0, y: 0.0, width: 1.0, height: 1.0, rotation: 0.0, z: 0, zoom: 1.0, pan_x: 0.0, pan_y: 0.0, tilt: 0.0 }
    }

    pub fn quarter_turns(&self) -> u32 {
        ((self.rotation / 90.0).round() as i64).rem_euclid(4) as u32
    }

    /// Aspect ratio of the photo as shown (after the per-tile rotation).
    pub fn shown_aspect(&self) -> f32 {
        let a = self.photo.aspect_ratio;
        if self.quarter_turns() % 2 == 1 {
            1.0 / a.max(0.01)
        } else {
            a
        }
    }

    /// Pixel size of the photo as shown (after the per-tile rotation).
    pub fn shown_size(&self) -> (f32, f32) {
        let (w, h) = (self.photo.width.max(1) as f32, self.photo.height.max(1) as f32);
        if self.quarter_turns() % 2 == 1 {
            (h, w)
        } else {
            (w, h)
        }
    }

    pub fn reset_crop(&mut self) {
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
    }
}

fn custom_w() -> u32 {
    16
}
fn custom_h() -> u32 {
    9
}
fn default_overlap() -> f32 {
    DEFAULT_OVERLAP
}
fn default_tilt() -> f32 {
    DEFAULT_TILT
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CollageProject {
    pub version: u32,
    pub aspect: AspectRatio,
    #[serde(default = "custom_w")]
    pub custom_w: u32,
    #[serde(default = "custom_h")]
    pub custom_h: u32,
    pub orientation: Orientation,
    pub background: Background,
    pub border: PhotoBorder,
    pub border_width: f32,
    pub border_gap: f32,
    pub border_opacity: f32,
    /// 0 = square corners, 0.5 = every tile becomes a circle.
    pub corner_radius: f32,
    pub layout: LayoutKind,
    /// "Fit" (true): whole photo visible. "Fill" (false): photo covers its tile.
    pub keep_photo_aspect: bool,
    pub spacing: f32,
    /// Overlap layout: how much photos grow over their neighbours (fraction of their size).
    #[serde(default = "default_overlap")]
    pub overlap: f32,
    /// Overlap layout: largest tilt in degrees.
    #[serde(default = "default_tilt")]
    pub tilt_degrees: f32,
    /// Overlap layout: soft drop shadow under each photo.
    #[serde(default = "yes")]
    pub shadow: bool,
    pub seed: u64,
    pub items: Vec<CollageItem>,
    #[serde(default)]
    pub arrangement: Option<Arrangement>,
}

impl Default for CollageProject {
    fn default() -> Self {
        Self {
            version: PROJECT_VERSION,
            aspect: AspectRatio::SixteenNine,
            custom_w: 16,
            custom_h: 9,
            orientation: Orientation::Landscape,
            background: Background::White,
            border: PhotoBorder::None,
            border_width: MIN_BORDER_WIDTH,
            border_gap: 0.0,
            border_opacity: 1.0,
            corner_radius: 0.0,
            layout: LayoutKind::SmartMosaic,
            keep_photo_aspect: true,
            spacing: DEFAULT_SPACING,
            overlap: DEFAULT_OVERLAP,
            tilt_degrees: DEFAULT_TILT,
            shadow: true,
            seed: 1,
            items: Vec::new(),
            arrangement: None,
        }
    }
}

impl CollageProject {
    pub fn base_aspect_ratio(&self) -> f32 {
        match self.aspect {
            AspectRatio::Custom => (self.custom_w.max(1) as f32 / self.custom_h.max(1) as f32).max(0.01),
            other => other.value(),
        }
    }

    /// Width / height of the canvas, with the orientation applied.
    pub fn effective_aspect_ratio(&self) -> f32 {
        let r = self.base_aspect_ratio();
        match self.orientation {
            Orientation::Landscape => r.max(1.0 / r),
            Orientation::Portrait => r.min(1.0 / r),
        }
    }

    /// Fit/Fill only applies to the mosaic layouts; Grid always crops to fill.
    pub fn fits_photos(&self) -> bool {
        self.keep_photo_aspect && self.layout != LayoutKind::Grid
    }

    /// Pick the canvas (1:1, 4:3, 3:2, 16:9 in either orientation) closest to the photos.
    pub fn choose_smart_canvas(&mut self) {
        let candidates = [
            (AspectRatio::Square, Orientation::Landscape),
            (AspectRatio::FourThree, Orientation::Landscape),
            (AspectRatio::ThreeTwo, Orientation::Landscape),
            (AspectRatio::SixteenNine, Orientation::Landscape),
            (AspectRatio::Square, Orientation::Portrait),
            (AspectRatio::FourThree, Orientation::Portrait),
            (AspectRatio::ThreeTwo, Orientation::Portrait),
            (AspectRatio::SixteenNine, Orientation::Portrait),
        ];
        let mut best: Option<(f32, AspectRatio, Orientation)> = None;
        for (aspect, orientation) in candidates {
            let canvas = match orientation {
                Orientation::Landscape => aspect.value(),
                Orientation::Portrait => 1.0 / aspect.value(),
            };
            let cost: f32 = self
                .items
                .iter()
                .map(|item| item.photo.visual_weight.max(0.2) * (canvas / item.shown_aspect().max(0.01)).ln().powi(2))
                .sum();
            if best.is_none_or(|(c, _, _)| cost < c) {
                best = Some((cost, aspect, orientation));
            }
        }
        if let Some((_, aspect, orientation)) = best {
            self.aspect = aspect;
            self.orientation = orientation;
        }
    }

    /// Full layout solve.
    pub fn relayout(&mut self) {
        layout::apply(self);
    }

    /// Re-place the current arrangement (spacing changed); solves only if needed.
    pub fn relayout_spacing(&mut self) {
        layout::apply_spacing(self);
    }

    pub fn swap_item_positions(&mut self, first: usize, second: usize) {
        if first == second || first >= self.items.len() || second >= self.items.len() {
            return;
        }
        if let Some(mut arrangement) = self.arrangement.take() {
            arrangement.swap(first, second);
            layout::place(self, arrangement);
        } else {
            let a = &self.items[first];
            let b = &self.items[second];
            let (ra, rb) = ((a.x, a.y, a.width, a.height), (b.x, b.y, b.width, b.height));
            let a = &mut self.items[first];
            (a.x, a.y, a.width, a.height) = rb;
            let b = &mut self.items[second];
            (b.x, b.y, b.width, b.height) = ra;
        }
    }

    pub fn shuffle(&mut self) {
        let n = self.items.len();
        if n < 2 {
            return;
        }
        self.seed = self.seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let mut r = self.seed;
        for i in (1..n).rev() {
            r = r.wrapping_mul(2862933555777941757).wrapping_add(3037000493);
            let j = (r % (i as u64 + 1)) as usize;
            self.items.swap(i, j);
        }
        self.relayout();
    }

    pub fn rotate(&mut self, index: usize, quarter_turns: i32) {
        let Some(item) = self.items.get_mut(index) else { return };
        item.rotation = (item.rotation + 90.0 * quarter_turns as f32).rem_euclid(360.0);
        item.reset_crop();
        // In Fit mode tiles follow the photo shape, so the layout must adapt.
        if self.fits_photos() {
            self.relayout();
        }
    }

    /// Overlap layout: put a photo above all others (the stacking stays with its place).
    pub fn bring_to_front(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        let top = self.items.iter().map(|i| i.z).max().unwrap_or(0) + 1;
        match self.arrangement.take() {
            Some(mut arrangement) => {
                arrangement.set_stacking(index, top);
                layout::place(self, arrangement);
            }
            None => self.items[index].z = top,
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
            self.relayout();
        }
    }

    /// Restore defaults (PIC's "Reset").
    pub fn reset_settings(&mut self) {
        let defaults = CollageProject::default();
        self.layout = defaults.layout;
        self.custom_w = defaults.custom_w;
        self.custom_h = defaults.custom_h;
        self.background = defaults.background;
        self.border = defaults.border;
        self.border_gap = defaults.border_gap;
        self.border_opacity = defaults.border_opacity;
        self.corner_radius = defaults.corner_radius;
        self.spacing = defaults.spacing;
        self.overlap = defaults.overlap;
        self.tilt_degrees = defaults.tilt_degrees;
        self.shadow = defaults.shadow;
        self.keep_photo_aspect = defaults.keep_photo_aspect;
        for item in &mut self.items {
            item.rotation = 0.0;
            item.reset_crop();
        }
        if !self.items.is_empty() {
            self.choose_smart_canvas();
        }
        self.relayout();
    }

    pub fn ratio_label(&self) -> String {
        let name = match self.aspect {
            AspectRatio::Custom => format!("{}:{}", self.custom_w, self.custom_h),
            other => other.short_name().to_string(),
        };
        if (self.base_aspect_ratio() - 1.0).abs() < 1e-6 {
            name
        } else {
            format!("{name} {}", self.orientation.label())
        }
    }
}
