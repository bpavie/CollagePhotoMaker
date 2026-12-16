//! Tile geometry shared by the on-screen preview and the export, so the exported file
//! matches the preview at any resolution. All sizes scale with the canvas.

use crate::model::{CollageItem, CollageProject, LayoutKind, MAX_BORDER_GAP, MAX_BORDER_WIDTH, MAX_ZOOM, MIN_BORDER_WIDTH};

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

    pub fn expand(self, d: f32) -> RectF {
        RectF { x: self.x - d, y: self.y - d, w: self.w + 2.0 * d, h: self.h + 2.0 * d }
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px <= self.x + self.w && py <= self.y + self.h
    }
}

/// Soft drop shadow under a tile (Overlap layout).
#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub dx: f32,
    pub dy: f32,
    /// Width of the soft edge.
    pub blur: f32,
    pub opacity: f32,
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
    /// Tilt in radians around `centre` (all rectangles above are before tilting).
    pub angle: f32,
    pub centre: (f32, f32),
    pub shadow: Option<Shadow>,
}

impl TileGeometry {
    /// Canvas point → tile space (undo the tilt).
    pub fn to_local(&self, px: f32, py: f32) -> (f32, f32) {
        rotate_about(px, py, self.centre, -self.angle)
    }

    /// Tile space → canvas point (apply the tilt).
    pub fn to_canvas(&self, x: f32, y: f32) -> (f32, f32) {
        rotate_about(x, y, self.centre, self.angle)
    }

    /// Axis-aligned canvas bounds of everything this tile paints (frame and shadow).
    pub fn paint_bounds(&self) -> RectF {
        let mut r = self.frame;
        let mut extra = 0.0;
        if let Some(s) = self.shadow {
            extra = s.blur + s.dx.abs().max(s.dy.abs());
        }
        r = r.expand(extra + 1.0);
        let corners = [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)];
        let pts = corners.map(|(x, y)| self.to_canvas(x, y));
        let (x0, x1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
        let (y0, y1) = pts.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
        RectF { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }

    /// Shadow opacity at a canvas point.
    pub fn shadow_alpha(&self, px: f32, py: f32) -> f32 {
        let Some(s) = self.shadow else { return 0.0 };
        let (lx, ly) = self.to_local(px - s.dx, py - s.dy);
        let d = rounded_rect_distance(self.frame, self.radius, lx, ly);
        ((s.blur * 0.5 - d) / s.blur.max(1e-3)).clamp(0.0, 1.0) * s.opacity
    }
}

pub fn rotate_about(x: f32, y: f32, (cx, cy): (f32, f32), angle: f32) -> (f32, f32) {
    if angle == 0.0 {
        return (x, y);
    }
    let (sin, cos) = angle.sin_cos();
    let (dx, dy) = (x - cx, y - cy);
    (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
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
    let overlap = project.layout == LayoutKind::Overlap;
    let angle = if overlap { item.tilt.to_radians() } else { 0.0 };
    let shadow = (overlap && project.shadow).then(|| Shadow {
        dx: short * 0.002,
        dy: short * 0.006,
        blur: short * 0.022,
        opacity: 0.45,
    });
    TileGeometry {
        slot,
        frame,
        radius,
        photo,
        photo_radius: (radius - inset).max(0.0),
        border,
        angle,
        centre: (slot.x + slot.w / 2.0, slot.y + slot.h / 2.0),
        shadow,
    }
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

/// Signed distance from (px, py) to a rounded rectangle (negative inside).
pub fn rounded_rect_distance(r: RectF, radius: f32, px: f32, py: f32) -> f32 {
    if r.w <= 0.0 || r.h <= 0.0 {
        return f32::MAX;
    }
    let (hw, hh) = (r.w * 0.5, r.h * 0.5);
    let radius = radius.clamp(0.0, hw.min(hh));
    let qx = (px - (r.x + hw)).abs() - hw + radius;
    let qy = (py - (r.y + hh)).abs() - hh + radius;
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - radius
}

/// Anti-aliased coverage (0..1) of pixel centre (px, py) by a rounded rectangle.
pub fn rounded_rect_coverage(r: RectF, radius: f32, px: f32, py: f32) -> f32 {
    (0.5 - rounded_rect_distance(r, radius, px, py)).clamp(0.0, 1.0)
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
    fn tilt_round_trips() {
        let (x, y) = rotate_about(10.0, 0.0, (0.0, 0.0), std::f32::consts::FRAC_PI_2);
        assert!(x.abs() < 1e-4 && (y - 10.0).abs() < 1e-4);
        let (bx, by) = rotate_about(x, y, (0.0, 0.0), -std::f32::consts::FRAC_PI_2);
        assert!((bx - 10.0).abs() < 1e-4 && by.abs() < 1e-4);
    }

    #[test]
    fn rotation_maps_corners() {
        // Top-left of a 90° clockwise view comes from the bottom-left of the original.
        assert_eq!(unrotate_uv(0.0, 0.0, 1), (0.0, 1.0));
        assert_eq!(unrotate_uv(0.0, 0.0, 3), (1.0, 0.0));
    }
}
