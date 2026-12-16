//! Layout dispatch and the "Mosaic" (Fill) recursive splitter. Port of PIC's
//! `collage/layout.rs` (MIT licence).

use crate::arrangement::{split, Arrangement, Gaps, Jitter, Node, Placement, Rect};
use crate::model::{CollageItem, CollageProject, LayoutKind};
use crate::rng::{mixed_seed, next_unit, random_index};
use crate::smart_mosaic;

/// Solve a new arrangement for the current photos and options.
pub fn apply(project: &mut CollageProject) {
    project.arrangement = None;
    if project.items.is_empty() {
        return;
    }
    let arrangement = match project.layout {
        LayoutKind::Grid => Arrangement::grid(project.items.len()),
        LayoutKind::Mosaic if project.keep_photo_aspect => smart_mosaic::fit_mosaic_arrangement(project),
        LayoutKind::Mosaic => mosaic(project),
        LayoutKind::SmartMosaic => smart_mosaic::arrangement(project),
        LayoutKind::Overlap => overlap(project),
    };
    place(project, arrangement);
}

/// Keep the composition and only recompute gutters; solve if there is nothing to keep.
pub fn apply_spacing(project: &mut CollageProject) {
    if let Some(arrangement) = project.arrangement.take() {
        if arrangement.photo_count() == project.items.len() {
            place(project, arrangement);
            return;
        }
    }
    apply(project);
}

pub fn place(project: &mut CollageProject, arrangement: Arrangement) {
    let placement = Placement {
        ratio: project.effective_aspect_ratio(),
        spacing: project.spacing,
        overlap: project.overlap,
        tilt_degrees: project.tilt_degrees,
    };
    arrangement.place(&mut project.items, placement);
    project.arrangement = Some(arrangement);
}

/// Overlap: a Smart AI composition whose places get a random offset, tilt and stacking
/// order. Overlap, tilt and spacing only re-place it, so sliders keep the composition.
fn overlap(project: &CollageProject) -> Arrangement {
    let base = smart_mosaic::arrangement(project);
    let n = project.items.len();
    let mut state = mixed_seed(project.seed, 0x0ae1_1a9e);
    let mut stacking: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        let j = random_index(&mut state, i + 1);
        stacking.swap(i, j);
    }
    let jitter = (0..n)
        .map(|i| {
            let dx = next_unit(&mut state) - 0.5;
            let dy = next_unit(&mut state) - 0.5;
            // Every photo visibly tilted, in either direction.
            let sign = if next_unit(&mut state) < 0.5 { -1.0 } else { 1.0 };
            let tilt = sign * (0.3 + 0.7 * next_unit(&mut state));
            Jitter { dx, dy, tilt, z: stacking[i] }
        })
        .collect();
    Arrangement::Overlap { base: Box::new(base), jitter }
}

fn mosaic(project: &CollageProject) -> Arrangement {
    let ratio = project.effective_aspect_ratio();
    let spacing = project.spacing;
    let root = Gaps::Fill.root(ratio, spacing);
    let indices: Vec<usize> = (0..project.items.len()).collect();
    let mut nodes = Vec::new();
    split_mosaic_region(&project.items, &indices, root, ratio, spacing, &mut nodes);
    Arrangement::Tree { nodes, gaps: Gaps::Fill }
}

fn split_mosaic_region(
    items: &[CollageItem],
    indices: &[usize],
    region: Rect,
    ratio: f32,
    spacing: f32,
    nodes: &mut Vec<Node>,
) -> usize {
    let n = indices.len();
    if n == 1 {
        nodes.push(Node::Photo(indices[0]));
        return nodes.len() - 1;
    }
    let target = if n >= 4 { 0.58 } else { 0.5 };
    let mut best: Option<(f32, bool, usize, f32)> = None;
    for split_vertical in [true, false] {
        let total: f32 = indices.iter().map(|&i| mosaic_weight(&items[i], split_vertical)).sum();
        let mut acc = 0.0;
        for split_at in 1..n {
            acc += mosaic_weight(&items[indices[split_at - 1]], split_vertical);
            let weight_fraction = acc / total.max(0.01);
            let fraction = mosaic_split_fraction(weight_fraction, target, n, false);
            let gutter = Gaps::Fill.gutter(region, split_vertical, ratio, spacing);
            let (a, b) = split(region, split_vertical, fraction, gutter);
            let crop = region_crop_cost(items, &indices[..split_at], a.w / a.h, false)
                + region_crop_cost(items, &indices[split_at..], b.w / b.h, false);
            let balance = (fraction - target).abs() * 0.12;
            let orient = if (region.w / region.h >= 1.15) == split_vertical { 0.0 } else { 0.04 };
            let score = crop + balance + orient;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, split_vertical, split_at, fraction));
            }
        }
    }
    let (_, vertical, split_at, fraction) = best.expect("at least two photos");
    let gutter = Gaps::Fill.gutter(region, vertical, ratio, spacing);
    let (a, b) = split(region, vertical, fraction, gutter);
    let first = split_mosaic_region(items, &indices[..split_at], a, ratio, spacing, nodes);
    let second = split_mosaic_region(items, &indices[split_at..], b, ratio, spacing, nodes);
    nodes.push(Node::Split { first, second, vertical, fraction });
    nodes.len() - 1
}

fn mosaic_weight(item: &CollageItem, vertical: bool) -> f32 {
    let aspect = item.shown_aspect().max(0.1);
    if vertical {
        aspect
    } else {
        1.0 / aspect
    }
}

fn mosaic_split_fraction(weight_fraction: f32, target: f32, n: usize, keep: bool) -> f32 {
    let feature = if n == 2 && !keep { 0.65 } else { target };
    let bias = if keep {
        0.08
    } else if n == 2 {
        0.65
    } else {
        0.25
    };
    (weight_fraction * (1.0 - bias) + feature * bias).clamp(0.28, 0.72)
}

fn region_crop_cost(items: &[CollageItem], indices: &[usize], tile_ratio: f32, keep: bool) -> f32 {
    indices
        .iter()
        .map(|&i| {
            let source = items[i].shown_aspect().max(0.1);
            let m = (tile_ratio.max(0.01) / source).ln().abs();
            let weight = if keep { 5.0 } else { 1.0 };
            let extreme = if keep && m > 1.2 { 100.0 } else { 0.0 };
            weight * (m * m + (m - 0.8).max(0.0) * 2.0) + extreme
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AspectRatio, CollagePhoto, Orientation};

    pub fn project(count: usize, layout: LayoutKind, keep: bool) -> CollageProject {
        let aspects = [0.48, 2.35, 0.62, 1.75, 0.78, 1.35, 2.05, 0.55, 1.1];
        let items = (0..count)
            .map(|i| {
                CollageItem::new(CollagePhoto {
                    id: i as u64 + 1,
                    path: format!("photo-{i}.jpg").into(),
                    width: (aspects[i % aspects.len()] * 1000.0) as u32,
                    height: 1000,
                    aspect_ratio: aspects[i % aspects.len()],
                    visual_weight: if i == 0 { 0.9 } else { 0.5 },
                })
            })
            .collect();
        CollageProject {
            aspect: AspectRatio::SixteenNine,
            orientation: Orientation::Landscape,
            spacing: 0.02,
            layout,
            keep_photo_aspect: keep,
            items,
            ..CollageProject::default()
        }
    }

    fn assert_valid(p: &CollageProject) {
        for (i, a) in p.items.iter().enumerate() {
            assert!(a.width > 0.0 && a.height > 0.0, "item {i} empty");
            assert!(a.x >= -1e-4 && a.y >= -1e-4 && a.x + a.width <= 1.0 + 1e-4 && a.y + a.height <= 1.0 + 1e-4, "item {i} outside");
            for b in &p.items[..i] {
                let ox = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                let oy = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                assert!(ox <= 1e-4 || oy <= 1e-4, "tiles overlap");
            }
        }
    }

    #[test]
    fn every_layout_fills_the_canvas_without_overlap() {
        for layout in [LayoutKind::Grid, LayoutKind::Mosaic, LayoutKind::SmartMosaic] {
            for keep in [true, false] {
                for count in [1, 2, 3, 5, 7, 9, 12, 24] {
                    let mut p = project(count, layout, keep);
                    p.relayout();
                    assert_eq!(p.items.len(), count);
                    assert_valid(&p);
                }
            }
        }
    }

    #[test]
    fn overlap_layout_overlaps_tilts_and_stays_on_the_canvas() {
        for count in [1, 2, 5, 9, 16] {
            let mut p = project(count, LayoutKind::Overlap, true);
            p.relayout();
            let ratio = p.effective_aspect_ratio();
            for item in &p.items {
                // Every rotated corner lies inside the canvas.
                let (sin, cos) = item.tilt.to_radians().sin_cos();
                let (cx, cy) = ((item.x + item.width / 2.0) * ratio, item.y + item.height / 2.0);
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let (dx, dy) = (sx * item.width * ratio / 2.0, sy * item.height / 2.0);
                    let (x, y) = (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos);
                    assert!(x >= -1e-3 && x <= ratio + 1e-3 && y >= -1e-3 && y <= 1.0 + 1e-3, "corner outside the canvas");
                }
                assert!(item.tilt.abs() <= p.tilt_degrees + 1e-4 && item.tilt.abs() >= 0.3 * p.tilt_degrees - 1e-4);
            }
            let mut z: Vec<usize> = p.items.iter().map(|i| i.z).collect();
            z.sort();
            assert_eq!(z, (0..count).collect::<Vec<_>>(), "stacking is a permutation");
            if count >= 2 {
                let overlapping = (0..count).any(|i| {
                    (0..i).any(|j| {
                        let (a, b) = (&p.items[i], &p.items[j]);
                        (a.x + a.width).min(b.x + b.width) > a.x.max(b.x) + 1e-3
                            && (a.y + a.height).min(b.y + b.height) > a.y.max(b.y) + 1e-3
                    })
                });
                assert!(overlapping, "photos should overlap");
            }
        }
    }

    #[test]
    fn overlap_swap_and_bring_to_front_keep_places() {
        let mut p = project(5, LayoutKind::Overlap, true);
        p.relayout();
        let (z3, tilt3) = (p.items[3].z, p.items[3].tilt);
        p.swap_item_positions(0, 3);
        assert_eq!((p.items[0].z, p.items[0].tilt), (z3, tilt3), "place keeps its tilt and stacking");
        p.bring_to_front(2);
        assert!(p.items.iter().all(|i| i.z <= p.items[2].z));
        p.overlap = 0.2;
        p.relayout_spacing();
        assert!(p.items.iter().all(|i| i.z <= p.items[2].z), "front stays after re-placing");
    }

    #[test]
    fn other_layouts_are_not_tilted() {
        let mut p = project(5, LayoutKind::Overlap, true);
        p.relayout();
        p.layout = LayoutKind::Grid;
        p.relayout();
        assert!(p.items.iter().all(|i| i.tilt == 0.0));
    }

    #[test]
    fn same_seed_gives_same_layout() {
        let mut a = project(9, LayoutKind::SmartMosaic, true);
        let mut b = a.clone();
        a.relayout();
        b.relayout();
        let rect = |p: &CollageProject| p.items.iter().map(|i| (i.x, i.y, i.width, i.height)).collect::<Vec<_>>();
        assert_eq!(rect(&a), rect(&b));
    }

    #[test]
    fn swap_exchanges_places_and_survives_spacing_changes() {
        let mut p = project(5, LayoutKind::Mosaic, false);
        p.relayout();
        let (a0, b0) = ((p.items[0].x, p.items[0].y), (p.items[3].x, p.items[3].y));
        p.swap_item_positions(0, 3);
        assert_eq!((p.items[3].x, p.items[3].y), a0);
        assert_eq!((p.items[0].x, p.items[0].y), b0);
        let centre = |i: &CollageItem| (i.x + i.width / 2.0, i.y + i.height / 2.0);
        let before = centre(&p.items[3]);
        p.spacing = 0.05;
        p.relayout_spacing();
        let after = centre(&p.items[3]);
        assert!((before.0 - after.0).abs() < 0.05 && (before.1 - after.1).abs() < 0.05, "swap lost after spacing change");
        assert_valid(&p);
    }

    #[test]
    fn smart_layout_keeps_photo_shapes_close() {
        let mut p = project(9, LayoutKind::SmartMosaic, true);
        p.relayout();
        let ratio = p.effective_aspect_ratio();
        for item in &p.items {
            let tile = item.width * ratio / item.height;
            let mismatch = (tile / item.shown_aspect()).ln().abs();
            assert!(mismatch < 0.9, "tile shape far from photo shape: {mismatch}");
        }
    }
}
