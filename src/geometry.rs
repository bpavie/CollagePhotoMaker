//! Tile geometry shared by the on-screen preview and the export, so the exported file
//! matches the preview at any resolution. All sizes scale with the canvas.

use crate::model::{CollageItem, CollageProject, MAX_BORDER_GAP, MAX_BORDER_WIDTH, MAX_ZOOM, MIN_BORDER_WIDTH};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn inset(self, d: f32) -> RectF {
        let d = d.min(self.w / 2.0).min(self.h / 2.0).max(0.0);
        RectF { x: self.x + d, y: self.y + d, w: self.w - 2.0 * d, h: self.h - 2.0 * d }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Border {
    pub width: f32,
    pub rgb: [u8; 3],
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TileGeometry {
    /// The cell given by the layout.
    pub slot: RectF,
    /// Visible outline (rounded with `radius`); the border is drawn inside it.
    pub frame: RectF,
    pub radius: f32,
    /// Where the photo is drawn (rounded with `photo_radius`).
    pub photo: RectF,
    pub photo_radius: f32,
    pub border: Option<Border>,
}

/// Largest rectangle of `aspect` centred in `slot` (Fit mode).
pub fn fit_content_rect(slot: RectF, aspect: f32) -> RectF {
    let aspect = aspect.max(0.01);
    let w = slot.w.min(slot.h * aspect);
    let h = w / aspect;
    RectF { x: slot.x + (slot.w - w) / 2.0, y: slot.y + (slot.h - h) / 2.0, w, h }
}

/// Like PIC, 50% gives a true circle: in the upper half of the range (pill → circle) the
/// tile narrows towards a square. Unlike PIC, tiles keep their full size up to 25%, so
/// ordinary rounded corners do not open gaps in the layout.
pub fn rounded_bounds(r: RectF, radius: f32) -> RectF {
    let side = r.w.min(r.h);
    let p = ((radius.clamp(0.0, 0.5) - 0.25) / 0.25).clamp(0.0, 1.0);
    let w = r.w - (r.w - side) * p;
    let h = r.h - (r.h - side) * p;
    RectF { x: r.x + (r.w - w) / 2.0, y: r.y + (r.h - h) / 2.0, w, h }
}

pub fn border_width_px(short_side: f32, fraction: f32) -> f32 {
    short_side * fraction.clamp(MIN_BORDER_WIDTH, MAX_BORDER_WIDTH) * 0.4
}

pub fn border_gap_px(short_side: f32, fraction: f32) -> f32 {
    short_side * fraction.clamp(0.0, MAX_BORDER_GAP)
}

/// Geometry of one tile on a canvas of `cw` × `ch` pixels (origin at the canvas corner).
pub fn tile_geometry(project: &CollageProject, item: &CollageItem, cw: f32, ch: f32) -> TileGeometry {
    let slot = RectF { x: item.x * cw, y: item.y * ch, w: (item.width * cw).max(1.0), h: (item.height * ch).max(1.0) };
    let base = if project.fits_photos() { fit_content_rect(slot, item.shown_aspect()) } else { slot };
    let radius_fraction = project.corner_radius.clamp(0.0, 0.5);
    let frame = rounded_bounds(base, radius_fraction);
    let radius = radius_fraction * frame.w.min(frame.h);
    let short = cw.min(ch);

    let border = project.border.rgb().map(|rgb| Border {
        width: border_width_px(short, project.border_width),
        rgb,
        opacity: project.border_opacity.clamp(0.1, 1.0),
    });
    let inset = match border {
        None => 0.0,
        Some(b) => {
            let gap = border_gap_px(short, project.border_gap);
            if gap > 0.0 {
                b.width + gap
            } else if b.opacity >= 0.999 {
                b.width
            } else {
                0.0 // translucent band drawn over the photo
            }
        }
    };
    let photo = frame.inset(inset);
    TileGeometry { slot, frame, radius, photo, photo_radius: (radius - inset).max(0.0), border }
}

/// Part of the (rotated) source image shown in a `dst_w` × `dst_h` area: cover-crop, then
/// zoom and pan. Returns a rectangle in source pixels.
pub fn crop_rect(src_w: f32, src_h: f32, dst_w: f32, dst_h: f32, zoom: f32, pan_x: f32, pan_y: f32) -> RectF {
    let scale = (dst_w / src_w).max(dst_h / src_h) * zoom.clamp(1.0, MAX_ZOOM);
    let w = (dst_w / scale).min(src_w);
    let h = (dst_h / scale).min(src_h);
    let x = (src_w - w) / 2.0 * (1.0 + pan_x.clamp(-1.0, 1.0));
    let y = (src_h - h) / 2.0 * (1.0 + pan_y.clamp(-1.0, 1.0));
    RectF { x, y, w, h }
}

/// Anti-aliased coverage (0..1) of pixel centre (px, py) by a rounded rectangle.
pub fn rounded_rect_coverage(r: RectF, radius: f32, px: f32, py: f32) -> f32 {
    if r.w <= 0.0 || r.h <= 0.0 {
        return 0.0;
    }
    let (hw, hh) = (r.w * 0.5, r.h * 0.5);
    let radius = radius.clamp(0.0, hw.min(hh));
    let qx = (px - (r.x + hw)).abs() - hw + radius;
    let qy = (py - (r.y + hh)).abs() - hh + radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let distance = outside + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

/// Map a point given in normalised coordinates of the rotated photo back to the
/// unrotated texture (rotation is clockwise by `quarter_turns`).
pub fn unrotate_uv(u: f32, v: f32, quarter_turns: u32) -> (f32, f32) {
    match quarter_turns % 4 {
        1 => (v, 1.0 - u),
        2 => (1.0 - u, 1.0 - v),
        3 => (1.0 - v, u),
        _ => (u, v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_covers_destination_with_same_aspect() {
        let c = crop_rect(6000.0, 4000.0, 100.0, 100.0, 1.0, 0.0, 0.0);
        assert!((c.w - 4000.0).abs() < 0.01 && (c.h - 4000.0).abs() < 0.01);
        assert!((c.x - 1000.0).abs() < 0.01 && c.y.abs() < 0.01);
        let left = crop_rect(6000.0, 4000.0, 100.0, 100.0, 1.0, -1.0, 0.0);
        assert!(left.x.abs() < 0.01);
        let zoomed = crop_rect(6000.0, 4000.0, 100.0, 100.0, 2.0, 0.0, 0.0);
        assert!((zoomed.w - 2000.0).abs() < 0.01);
    }

    #[test]
    fn small_radius_keeps_tile_size() {
        let r = RectF { x: 0.0, y: 0.0, w: 300.0, h: 100.0 };
        assert_eq!(rounded_bounds(r, 0.12), r);
    }

    #[test]
    fn half_radius_gives_a_circle() {
        let r = rounded_bounds(RectF { x: 0.0, y: 0.0, w: 300.0, h: 100.0 }, 0.5);
        assert!((r.w - 100.0).abs() < 1e-3 && (r.x - 100.0).abs() < 1e-3);
        assert_eq!(rounded_rect_coverage(r, 50.0, 102.0, 2.0), 0.0);
        assert_eq!(rounded_rect_coverage(r, 50.0, 150.0, 50.0), 1.0);
    }

    #[test]
    fn rotation_maps_corners() {
        // Top-left of a 90° clockwise view comes from the bottom-left of the original.
        assert_eq!(unrotate_uv(0.0, 0.0, 1), (0.0, 1.0));
        assert_eq!(unrotate_uv(0.0, 0.0, 3), (1.0, 0.0));
    }
}
