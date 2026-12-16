//! Layout arrangements: a uniform grid or a guillotine split tree.
//! Port of PIC's `collage/arrangement.rs` (MIT licence).
//!
//! Tree rectangles are computed in physical canvas units (width = aspect ratio, height = 1)
//! so gutters are the same thickness horizontally and vertically, then normalised to 0..1.

use serde::{Deserialize, Serialize};

use crate::model::CollageItem;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gaps {
    Smart,
    Fill,
}

impl Gaps {
    pub fn gap(self, spacing: f32) -> f32 {
        match self {
            Gaps::Smart => spacing.clamp(0.0, 0.06) * 0.65,
            Gaps::Fill => spacing.clamp(0.0, 0.08),
        }
    }

    pub fn cap(self) -> f32 {
        match self {
            Gaps::Smart => 0.15,
            Gaps::Fill => 0.2,
        }
    }

    pub fn canvas_ratio(self, ratio: f32) -> f32 {
        match self {
            Gaps::Smart => ratio,
            Gaps::Fill => ratio.max(0.01),
        }
    }

    /// The canvas minus its outer margin.
    pub fn root(self, ratio: f32, spacing: f32) -> Rect {
        let g = self.gap(spacing);
        let r = self.canvas_ratio(ratio);
        match self {
            Gaps::Smart => Rect { x: g * r, y: g, w: r * (1.0 - 2.0 * g), h: 1.0 - 2.0 * g },
            Gaps::Fill => {
                let hz = g * r;
                Rect { x: hz, y: g, w: (r - 2.0 * hz).max(0.01), h: (1.0 - 2.0 * g).max(0.01) }
            }
        }
    }

    pub fn gutter(self, rect: Rect, vertical: bool, ratio: f32, spacing: f32) -> f32 {
        let g = self.gap(spacing);
        if vertical {
            (g * self.canvas_ratio(ratio)).min(rect.w * self.cap())
        } else {
            g.min(rect.h * self.cap())
        }
    }
}

/// Split `rect` into two parts; `vertical` means a vertical cut (side by side).
pub fn split(rect: Rect, vertical: bool, fraction: f32, gutter: f32) -> (Rect, Rect) {
    if vertical {
        let aw = (rect.w - gutter) * fraction;
        (Rect { w: aw, ..rect }, Rect { x: rect.x + aw + gutter, w: rect.w - aw - gutter, ..rect })
    } else {
        let ah = (rect.h - gutter) * fraction;
        (Rect { h: ah, ..rect }, Rect { y: rect.y + ah + gutter, h: rect.h - ah - gutter, ..rect })
    }
}

/// Tree node. Children are always stored before their parent; the root is the last node.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Photo(usize),
    Split { first: usize, second: usize, vertical: bool, fraction: f32 },
}

/// Per-place randomness of the Overlap layout. It belongs to the place, not the photo,
/// so swapping two photos keeps the composition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Jitter {
    /// Offset of the centre, -0.5..0.5, scaled by the overlap and the tile size.
    pub dx: f32,
    pub dy: f32,
    /// Tilt, -1..1, scaled by the maximum tilt.
    pub tilt: f32,
    /// Stacking order (higher is on top).
    pub z: usize,
}

/// Values that turn an arrangement into rectangles.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub ratio: f32,
    pub spacing: f32,
    pub overlap: f32,
    pub tilt_degrees: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Arrangement {
    /// Cells in reading order; `slots[cell]` is the item index shown there.
    Grid { slots: Vec<usize> },
    Tree { nodes: Vec<Node>, gaps: Gaps },
    /// A base layout whose tiles are enlarged, shifted and tilted so they overlap.
    /// `jitter[i]` is the place currently holding item `i`.
    Overlap { base: Box<Arrangement>, jitter: Vec<Jitter> },
}

impl Arrangement {
    pub fn grid(n: usize) -> Self {
        Arrangement::Grid { slots: (0..n).collect() }
    }

    pub fn photo_count(&self) -> usize {
        match self {
            Arrangement::Grid { slots } => slots.len(),
            Arrangement::Tree { nodes, .. } => nodes.iter().filter(|n| matches!(n, Node::Photo(_))).count(),
            Arrangement::Overlap { base, .. } => base.photo_count(),
        }
    }

    /// Overlap layout: stacking order of the place holding `item`.
    pub fn set_stacking(&mut self, item: usize, z: usize) {
        if let Arrangement::Overlap { jitter, .. } = self {
            if let Some(j) = jitter.get_mut(item) {
                j.z = z;
            }
        }
    }

    /// Exchange the places of two items; the split fractions are kept.
    pub fn swap(&mut self, a: usize, b: usize) {
        let exchange = |i: &mut usize| {
            if *i == a {
                *i = b;
            } else if *i == b {
                *i = a;
            }
        };
        match self {
            Arrangement::Grid { slots } => slots.iter_mut().for_each(exchange),
            Arrangement::Tree { nodes, .. } => {
                for node in nodes.iter_mut() {
                    if let Node::Photo(i) = node {
                        exchange(i);
                    }
                }
            }
            Arrangement::Overlap { base, jitter } => {
                base.swap(a, b);
                if a < jitter.len() && b < jitter.len() {
                    jitter.swap(a, b);
                }
            }
        }
    }

    /// Write each item's normalised rectangle (and tilt and stacking order).
    pub fn place(&self, items: &mut [CollageItem], placement: Placement) {
        let Placement { ratio, spacing, .. } = placement;
        match self {
            Arrangement::Grid { slots } => {
                let count = slots.len().max(1);
                let columns = (count as f32).sqrt().ceil() as usize;
                let rows = count.div_ceil(columns);
                let gap = spacing.clamp(0.0, 0.12);
                let width = (1.0 - gap * (columns + 1) as f32) / columns as f32;
                let height = (1.0 - gap * (rows + 1) as f32) / rows as f32;
                for (cell, &index) in slots.iter().enumerate() {
                    let Some(item) = items.get_mut(index) else { continue };
                    let (col, row) = (cell % columns, cell / columns);
                    item.x = gap + col as f32 * (width + gap);
                    item.y = gap + row as f32 * (height + gap);
                    item.width = width;
                    item.height = height;
                    item.z = cell;
                    item.tilt = 0.0;
                }
            }
            Arrangement::Tree { nodes, gaps } => {
                let rects = tree_rects(nodes, *gaps, items.len(), ratio, spacing);
                let r = gaps.canvas_ratio(ratio);
                for (i, (item, rect)) in items.iter_mut().zip(rects).enumerate() {
                    match gaps {
                        Gaps::Smart => {
                            item.x = rect.x / r;
                            item.y = rect.y;
                            item.width = (rect.w / r).min(1.0 - item.x);
                            item.height = rect.h.min(1.0 - item.y);
                        }
                        Gaps::Fill => {
                            item.x = (rect.x / r).clamp(0.0, 1.0);
                            item.y = rect.y.clamp(0.0, 1.0);
                            item.width = (rect.w / r).min((1.0 - item.x).max(0.0));
                            item.height = rect.h.min((1.0 - item.y).max(0.0));
                        }
                    }
                    item.z = i;
                    item.tilt = 0.0;
                }
            }
            Arrangement::Overlap { base, jitter } => {
                base.place(items, placement);
                let overlap = placement.overlap.clamp(0.0, 1.0);
                let grow = 1.0 + overlap;
                for (i, item) in items.iter_mut().enumerate() {
                    let j = jitter.get(i).copied().unwrap_or_default();
                    let cx = item.x + item.width * (0.5 + j.dx * overlap);
                    let cy = item.y + item.height * (0.5 + j.dy * overlap);
                    let w = (item.width * grow).min(1.0);
                    let h = (item.height * grow).min(1.0);
                    let cx = cx.clamp(w / 2.0, 1.0 - w / 2.0);
                    let cy = cy.clamp(h / 2.0, 1.0 - h / 2.0);
                    item.x = cx - w / 2.0;
                    item.y = cy - h / 2.0;
                    item.width = w;
                    item.height = h;
                    item.tilt = j.tilt * placement.tilt_degrees;
                    item.z = j.z;
                }
                fit_tilted_inside(items, ratio, spacing);
            }
        }
    }
}

/// Rectangles (physical units) of every item in a split tree.
pub fn tree_rects(nodes: &[Node], gaps: Gaps, count: usize, ratio: f32, spacing: f32) -> Vec<Rect> {
    let mut result = vec![Rect::default(); count];
    if nodes.is_empty() {
        return result;
    }
    let mut stack = vec![(nodes.len() - 1, gaps.root(ratio, spacing))];
    while let Some((index, rect)) = stack.pop() {
        match nodes[index] {
            Node::Photo(item) => {
                if item < count {
                    result[item] = rect;
                }
            }
            Node::Split { first, second, vertical, fraction } => {
                let gutter = gaps.gutter(rect, vertical, ratio, spacing);
                let (a, b) = split(rect, vertical, fraction, gutter);
                stack.push((first, a));
                stack.push((second, b));
            }
        }
    }
    result
}

/// Shrink and centre tilted tiles so their rotated corners stay inside the canvas, with a
/// margin of `spacing` (physical units, so the margin is even on all sides).
fn fit_tilted_inside(items: &mut [CollageItem], ratio: f32, spacing: f32) {
    if items.is_empty() {
        return;
    }
    let ratio = ratio.max(0.01);
    let margin = spacing.clamp(0.0, 0.08);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for item in items.iter() {
        let (sin, cos) = item.tilt.to_radians().sin_cos();
        let (hw, hh) = (item.width * ratio / 2.0, item.height / 2.0);
        let ex = hw * cos.abs() + hh * sin.abs();
        let ey = hw * sin.abs() + hh * cos.abs();
        let (cx, cy) = ((item.x + item.width / 2.0) * ratio, item.y + item.height / 2.0);
        x0 = x0.min(cx - ex);
        x1 = x1.max(cx + ex);
        y0 = y0.min(cy - ey);
        y1 = y1.max(cy + ey);
    }
    let scale = ((ratio - 2.0 * margin) / (x1 - x0).max(1e-6)).min((1.0 - 2.0 * margin) / (y1 - y0).max(1e-6)).min(1.0);
    let (bx, by) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    for item in items.iter_mut() {
        let cx = (item.x + item.width / 2.0) * ratio;
        let cy = item.y + item.height / 2.0;
        let (ncx, ncy) = (ratio / 2.0 + (cx - bx) * scale, 0.5 + (cy - by) * scale);
        item.width *= scale;
        item.height *= scale;
        item.x = ncx / ratio - item.width / 2.0;
        item.y = ncy - item.height / 2.0;
    }
}
