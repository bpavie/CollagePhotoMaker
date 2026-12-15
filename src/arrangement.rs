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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Arrangement {
    /// Cells in reading order; `slots[cell]` is the item index shown there.
    Grid { slots: Vec<usize> },
    Tree { nodes: Vec<Node>, gaps: Gaps },
}

impl Arrangement {
    pub fn grid(n: usize) -> Self {
        Arrangement::Grid { slots: (0..n).collect() }
    }

    pub fn photo_count(&self) -> usize {
        match self {
            Arrangement::Grid { slots } => slots.len(),
            Arrangement::Tree { nodes, .. } => nodes.iter().filter(|n| matches!(n, Node::Photo(_))).count(),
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
        }
    }

    /// Write each item's normalised rectangle.
    pub fn place(&self, items: &mut [CollageItem], ratio: f32, spacing: f32) {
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
                }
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
