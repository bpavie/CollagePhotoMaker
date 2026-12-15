//! "Smart AI" layout and the Fit variant of Mosaic: simulated annealing over random split
//! trees, scored on crop, empty space, repetition, balance and visual weight.
//! Port of PIC's `collage/smart_mosaic.rs` (MIT licence).

use rayon::prelude::*;

use crate::arrangement::{tree_rects, Arrangement, Gaps, Node, Rect};
use crate::model::CollageProject;
use crate::rng::{mixed_seed, next_unit, random_index};

const CANDIDATES: u64 = 40;
const REFINEMENTS: usize = 180;

#[derive(Clone, Copy)]
enum SNode {
    Photo(usize),
    Split { first: usize, second: usize, vertical: bool, bias: f32 },
}

#[derive(Default)]
struct Score {
    crop: f32,
    empty: f32,
    repeated_shape: f32,
    repeated_size: f32,
    tiny: f32,
    balance: f32,
    edge_bias: f32,
    mismatch: f32,
    hierarchy: f32,
    visual_priority: f32,
}

impl Score {
    fn total(&self, contain: bool) -> f32 {
        self.crop * 12.0
            + self.empty * if contain { 32.0 } else { 12.0 }
            + self.repeated_shape
            + self.repeated_size * 1.4
            + self.tiny * 14.0
            + self.balance * 3.0
            + self.edge_bias * 1.2
            + self.mismatch * 3.0
            + self.hierarchy * 3.0
            + self.visual_priority * 4.5
    }
}

pub fn arrangement(project: &CollageProject) -> Arrangement {
    let results: Vec<(f32, Vec<SNode>)> = (0..CANDIDATES).into_par_iter().map(|c| candidate(project, c)).collect();
    let mut best = 0;
    for i in 1..results.len() {
        if results[i].0 < results[best].0 {
            best = i;
        }
    }
    Arrangement::Tree { nodes: fractions(project, &results[best].1), gaps: Gaps::Smart }
}

/// Mosaic in Fit mode: the same search, but every photo counts equally.
pub fn fit_mosaic_arrangement(project: &CollageProject) -> Arrangement {
    let mut neutral = project.clone();
    for item in &mut neutral.items {
        item.photo.visual_weight = 0.5;
    }
    arrangement(&neutral)
}

fn candidate(project: &CollageProject, number: u64) -> (f32, Vec<SNode>) {
    let n = project.items.len();
    let keep = project.keep_photo_aspect;
    let mut state = mixed_seed(project.seed, number + 1);
    let mut order: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        let j = random_index(&mut state, i + 1);
        order.swap(i, j);
    }
    let mut tree = Vec::with_capacity(2 * n);
    build_tree(&order, &mut state, &mut tree);
    let mut current = score(project, &geometry(project, &tree), keep).total(keep);
    let mut best = (current, tree.clone());
    if n == 1 {
        return best;
    }
    let leaves: Vec<usize> = tree.iter().enumerate().filter(|(_, n)| matches!(n, SNode::Photo(_))).map(|(i, _)| i).collect();
    let branches: Vec<usize> = tree.iter().enumerate().filter(|(_, n)| matches!(n, SNode::Split { .. })).map(|(i, _)| i).collect();
    for step in 0..REFINEMENTS {
        let mut proposal = tree.clone();
        match step % 3 {
            0 => {
                let a = leaves[random_index(&mut state, leaves.len())];
                let b = leaves[random_index(&mut state, leaves.len())];
                proposal.swap(a, b);
            }
            1 => {
                let branch = branches[random_index(&mut state, branches.len())];
                if let SNode::Split { vertical, .. } = &mut proposal[branch] {
                    *vertical = !*vertical;
                }
            }
            _ => {
                let branch = branches[random_index(&mut state, branches.len())];
                if let SNode::Split { bias, .. } = &mut proposal[branch] {
                    *bias = (*bias + (next_unit(&mut state) - 0.5) * 0.32).clamp(-0.6, 0.6);
                }
            }
        }
        let value = score(project, &geometry(project, &proposal), keep).total(keep);
        if value < best.0 {
            best = (value, proposal.clone());
        }
        let temperature = 0.12 * (1.0 - step as f32 / REFINEMENTS as f32).powi(2);
        if value < current || next_unit(&mut state) < ((current - value) / temperature.max(0.0001)).exp() {
            tree = proposal;
            current = value;
        }
    }
    best
}

fn build_tree(order: &[usize], state: &mut u64, nodes: &mut Vec<SNode>) -> usize {
    if order.len() == 1 {
        nodes.push(SNode::Photo(order[0]));
        return nodes.len() - 1;
    }
    let len = order.len();
    let fraction = 0.25 + next_unit(state) * 0.5;
    let split = ((len as f32 * fraction).round() as usize).clamp(1, len - 1);
    let first = build_tree(&order[..split], state, nodes);
    let second = build_tree(&order[split..], state, nodes);
    let vertical = next_unit(state) > 0.5;
    nodes.push(SNode::Split { first, second, vertical, bias: 0.0 });
    nodes.len() - 1
}

/// Turn biases into split fractions that follow the photos' combined aspect ratios.
fn fractions(project: &CollageProject, tree: &[SNode]) -> Vec<Node> {
    let mut aspects = vec![1.0f32; tree.len()];
    let mut out = Vec::with_capacity(tree.len());
    for (i, node) in tree.iter().enumerate() {
        match *node {
            SNode::Photo(item) => {
                aspects[i] = project.items[item].shown_aspect().max(0.01);
                out.push(Node::Photo(item));
            }
            SNode::Split { first, second, vertical, bias } => {
                let (a1, a2) = (aspects[first], aspects[second]);
                aspects[i] = if vertical { a1 + a2 } else { 1.0 / (1.0 / a1 + 1.0 / a2) };
                let natural = if vertical { a1 / (a1 + a2) } else { a2 / (a1 + a2) };
                let odds = natural / (1.0 - natural).max(0.0001) * bias.exp();
                let fraction = (odds / (1.0 + odds)).clamp(0.04, 0.96);
                out.push(Node::Split { first, second, vertical, fraction });
            }
        }
    }
    out
}

fn geometry(project: &CollageProject, tree: &[SNode]) -> Vec<Rect> {
    tree_rects(
        &fractions(project, tree),
        Gaps::Smart,
        project.items.len(),
        project.effective_aspect_ratio(),
        project.spacing,
    )
}

fn score(project: &CollageProject, rects: &[Rect], keep: bool) -> Score {
    let ratio = project.effective_aspect_ratio();
    let count = rects.len().max(1) as f32;
    let areas: Vec<f32> = rects.iter().map(|r| r.w * r.h / ratio).collect();
    let average = (areas.iter().sum::<f32>() / count).max(f32::EPSILON);
    let visual_avg = project.items.iter().map(|i| i.photo.visual_weight).sum::<f32>() / count;
    let tolerance = project.spacing.clamp(0.0, 0.06) * 0.66 + 0.001;
    let (sqrt_ratio, sqrt_count) = (ratio.sqrt(), count.sqrt());

    let mut s = Score::default();
    let (mut visible, mut cx, mut cy) = (0.0f32, 0.0f32, 0.0f32);
    let (mut focal_mass, mut fcx, mut fcy, mut worst_tiny) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let (mut adjacent, mut pairs) = (0usize, 0usize);

    for (i, rect) in rects.iter().enumerate() {
        let item = &project.items[i];
        let aspect = rect.w / rect.h.max(f32::EPSILON);
        let mismatch = (aspect / item.shown_aspect().max(0.01)).ln().abs();
        let loss = 1.0 - (-mismatch).exp();
        let visible_area = areas[i] * if keep { 1.0 - loss } else { 1.0 };
        visible += visible_area;
        if !keep {
            s.crop += (loss + 8.0 * (loss - 0.25).max(0.0).powi(2)) / count;
        }
        s.mismatch += (mismatch.powi(2) + (mismatch - 0.5).max(0.0).powi(2)) / count;
        let relative = visible_area / average;
        let desired = item.photo.visual_weight / visual_avg.max(0.01);
        s.visual_priority += (desired - relative).max(0.0).powi(2) / count;
        s.tiny += (0.35 - relative).max(0.0).powi(2) * 1.15 / count;
        worst_tiny = worst_tiny.max((0.25 - relative).max(0.0).powi(2));
        let short = (rect.w / sqrt_ratio).min(rect.h * sqrt_ratio);
        s.tiny += (0.32 - short * sqrt_count).max(0.0).powi(2) * 1.2 / count;
        worst_tiny = worst_tiny.max((0.25 - short * sqrt_count).max(0.0).powi(2));

        let x = (rect.x + rect.w / 2.0) / ratio;
        let y = rect.y + rect.h / 2.0;
        cx += x * visible_area;
        cy += y * visible_area;
        let mass = (areas[i] / average - 1.0).max(0.0).powi(2);
        focal_mass += mass;
        fcx += x * mass;
        fcy += y * mass;
        s.edge_bias += mass * ((x - 0.5).abs().max((y - 0.5).abs()) - 0.25).max(0.0);

        for (j, other) in rects[..i].iter().enumerate() {
            pairs += 1;
            s.repeated_size += (1.0 - (areas[i] / areas[j].max(f32::EPSILON)).ln().abs() / 0.18).max(0.0);
            let gap_x = (rect.x - (other.x + other.w)).max(other.x - (rect.x + rect.w)).max(0.0) / ratio;
            let gap_y = (rect.y - (other.y + other.h)).max(other.y - (rect.y + rect.h)).max(0.0);
            let overlap_x = (rect.x + rect.w).min(other.x + other.w) > rect.x.max(other.x);
            let overlap_y = (rect.y + rect.h).min(other.y + other.h) > rect.y.max(other.y);
            if (gap_x <= tolerance && overlap_y) || (gap_y <= tolerance && overlap_x) {
                adjacent += 1;
                let other_aspect = other.w / other.h.max(f32::EPSILON);
                s.repeated_shape += (1.0 - (aspect / other_aspect).ln().abs() / 0.22).max(0.0);
            }
        }
    }

    s.empty = (1.0 - visible).max(0.0);
    s.tiny += worst_tiny * 8.0;
    s.repeated_shape /= adjacent.max(1) as f32;
    s.repeated_size /= pairs.max(1) as f32;
    let visible = visible.max(f32::EPSILON);
    s.balance = (cx / visible - 0.5).powi(2) + (cy / visible - 0.5).powi(2);
    if focal_mass > 0.0 {
        s.balance += (fcx / focal_mass - 0.5).powi(2) + (fcy / focal_mass - 0.5).powi(2);
        s.edge_bias /= focal_mass;
    }
    if rects.len() >= 3 {
        let mut sizes: Vec<f32> = areas.iter().map(|a| a / average).collect();
        sizes.sort_by(|a, b| b.total_cmp(a));
        let (s0, s2) = (sizes[0], sizes[2].max(f32::EPSILON));
        s.hierarchy = (1.65 - s0).max(0.0).powi(2)
            + (s0 - 3.2).max(0.0).powi(2)
            + (s2 - 1.35).max(0.0).powi(2)
            + (1.25 - s0 / s2).max(0.0).powi(2);
    }
    s
}
