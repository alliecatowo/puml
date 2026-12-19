use std::collections::BTreeMap;

use crate::model::FamilyDocument;
use crate::render::graph_layout::EdgeSpec;
use crate::render::relation::usecase_dependency_label;
use crate::render_core::Rect;

use super::super::class_types::ClassNodeBox;
use super::super::group_frames::ClassGroupFrameRect;
use super::types::UsecaseFanConnector;

/// Horizontal offset between a vertical edge centerline and a side-placed
/// label's conservative left/right bounding box edge (measured at 7 px/char).
///
/// At 7 px/char (`CHAR_WIDTH_PX`), `3 px` guarantees:
/// - the 2 px stroke (`[vx - 1, vx + 1]`) never touches or intersects the label,
/// - actual 11 px monospace glyph ink (~6.6 px/char) sits ~4–5 px clear of the
///   stroke centerline, and
/// - `invariants::check_label_edge_clearance` (`MIN_LABEL_CLEARANCE_PX = 4`)
///   still emits a clean halo rect starting at `vx + 1` (clear of the stroke),
///   preserving existing `#1481` edge-background invariants.
const VERT_LABEL_CLEARANCE_PX: i32 = 3;
const HORIZ_LABEL_ABOVE_OFFSET: i32 = 8;
const HORIZ_LABEL_BELOW_OFFSET: i32 = 16;

pub(super) struct UsecaseLabelPlacement {
    pub(super) label_overrides: BTreeMap<usize, (i32, i32)>,
    pub(super) label_boxes: BTreeMap<String, Rect>,
}

type Seg = ((i32, i32), (i32, i32));

struct LabelCandidate {
    lx: i32,
    ly: i32,
    base_cost: i32,
    host_seg: Seg,
}

struct PlacedRect {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

/// Compute clean, obstacle- and stroke-free positions for all usecase edge
/// labels (regular labels and `<<include>>` / `<<extend>>` stereotypes).
#[allow(clippy::too_many_arguments)]
pub(super) fn place_usecase_edge_labels(
    document: &FamilyDocument,
    gl_edges: &[EdgeSpec],
    edge_paths: &BTreeMap<String, Vec<(f64, f64)>>,
    node_boxes: &BTreeMap<String, ClassNodeBox>,
    frame_by_scope: &BTreeMap<String, ClassGroupFrameRect>,
    fan_connectors: &[UsecaseFanConnector],
    margin_x: i32,
    canvas_margin_y: i32,
) -> UsecaseLabelPlacement {
    let mut label_overrides: BTreeMap<usize, (i32, i32)> = BTreeMap::new();
    let mut label_boxes: BTreeMap<String, Rect> = BTreeMap::new();
    let mut placed_labels: Vec<PlacedRect> = Vec::new();

    // Collect all routed polyline & fan-connector segments once for fast clearance scoring.
    let mut all_segments: Vec<Seg> = Vec::new();
    for pts in edge_paths.values() {
        for seg in pts.windows(2) {
            let a = (seg[0].0.round() as i32, seg[0].1.round() as i32);
            let b = (seg[1].0.round() as i32, seg[1].1.round() as i32);
            if a != b {
                all_segments.push((a, b));
            }
        }
    }
    for fc in fan_connectors {
        all_segments.push(((fc.actor_cx, fc.stem_top_y), (fc.actor_cx, fc.bar_y)));
        if fc.min_x < fc.max_x {
            all_segments.push(((fc.min_x, fc.bar_y), (fc.max_x, fc.bar_y)));
        }
    }

    let frames: Vec<ClassGroupFrameRect> = frame_by_scope.values().copied().collect();

    for (rel_idx, rel) in document.relations.iter().enumerate() {
        if rel.hidden || rel.direction.is_some() {
            continue;
        }
        let Some(gl_edge) = gl_edges.get(rel_idx) else {
            continue;
        };
        if gl_edge.from == gl_edge.to {
            continue;
        }
        let dep = usecase_dependency_label(rel.label.as_deref())
            .or_else(|| usecase_dependency_label(rel.stereotype.as_deref()));
        let Some(label_text) = dep.or(rel.label.as_deref()) else {
            continue;
        };
        if label_text.trim().is_empty() {
            continue;
        }
        let Some(raw_pts) = edge_paths.get(&gl_edge.id) else {
            continue;
        };
        if raw_pts.len() < 2 {
            continue;
        }
        let pts: Vec<(i32, i32)> = raw_pts
            .iter()
            .map(|&(x, y)| (x.round() as i32, y.round() as i32))
            .collect();

        let lines: Vec<&str> = label_text.split('\n').collect();
        let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1) as i32;
        let inv_half_w = (max_chars * 7) / 2;
        let clamp_half_w = (max_chars * 3).max(18);
        let n_lines = lines.len().max(1) as i32;
        let extra_half_h = ((n_lines - 1) * 13) / 2;

        // Gather non-degenerate segments sorted longest-first.
        let mut segs: Vec<(Seg, i64)> = pts
            .windows(2)
            .filter_map(|w| {
                let dx = (w[1].0 - w[0].0) as i64;
                let dy = (w[1].1 - w[0].1) as i64;
                let len2 = dx * dx + dy * dy;
                (len2 > 0).then_some(((w[0], w[1]), len2))
            })
            .collect();
        if segs.is_empty() {
            continue;
        }
        segs.sort_by_key(|entry| std::cmp::Reverse(entry.1));

        let endpoints = [pts[0], pts[pts.len() - 1]];
        let mut candidates: Vec<LabelCandidate> = Vec::new();

        for (seg_rank, &((a, b), _)) in segs.iter().take(2).enumerate() {
            let host_seg = (a, b);
            let seg_cost = (seg_rank as i32) * 45;
            let dx = b.0 - a.0;
            let dy = b.1 - a.1;
            if dy.abs() <= 1 {
                // Horizontal segment: prefer centered above, then below, then shifted along segment.
                let seg_y = (a.1 + b.1) / 2;
                let x_lo = a.0.min(b.0);
                let x_hi = a.0.max(b.0);
                let span = x_hi - x_lo;
                for (fi, &frac_num) in [50, 40, 60].iter().enumerate() {
                    if fi > 0 && span < inv_half_w * 2 + 24 {
                        continue;
                    }
                    let cx = x_lo + (span * frac_num) / 100;
                    let f_cost = (fi as i32) * 12;
                    candidates.push(LabelCandidate {
                        lx: cx,
                        ly: seg_y - HORIZ_LABEL_ABOVE_OFFSET,
                        base_cost: seg_cost + f_cost,
                        host_seg,
                    });
                    candidates.push(LabelCandidate {
                        lx: cx,
                        ly: seg_y + HORIZ_LABEL_BELOW_OFFSET,
                        base_cost: seg_cost + f_cost + 8,
                        host_seg,
                    });
                }
            } else if dx.abs() <= 1 {
                // Vertical segment: offset cleanly to the right (or left) of the stroke.
                let seg_x = (a.0 + b.0) / 2;
                let y_lo = a.1.min(b.1);
                let y_hi = a.1.max(b.1);
                let span = y_hi - y_lo;
                let usable_lo = (y_lo + 14).min((y_lo + y_hi) / 2);
                let usable_hi = (y_hi - 14).max((y_lo + y_hi) / 2);
                let usable_span = usable_hi - usable_lo;
                let fracs: &[i32] = if span >= 56 {
                    &[50, 62, 38, 72, 28]
                } else {
                    &[50]
                };
                for &(gap, gap_cost) in &[
                    (VERT_LABEL_CLEARANCE_PX, 0),
                    (VERT_LABEL_CLEARANCE_PX + 5, 25),
                ] {
                    for (fi, &frac_num) in fracs.iter().enumerate() {
                        let cy = usable_lo + (usable_span * frac_num) / 100 + 4;
                        let f_cost = (fi as i32) * 5;
                        // Prefer right of vertical stroke, then left.
                        candidates.push(LabelCandidate {
                            lx: seg_x + gap + inv_half_w,
                            ly: cy,
                            base_cost: seg_cost + gap_cost + f_cost,
                            host_seg,
                        });
                        candidates.push(LabelCandidate {
                            lx: seg_x - gap - inv_half_w,
                            ly: cy,
                            base_cost: seg_cost + gap_cost + f_cost + 4,
                            host_seg,
                        });
                    }
                }
            } else {
                // Diagonal segment: offset perpendicular to midpoint on either side.
                let mx = (a.0 + b.0) / 2;
                let my = (a.1 + b.1) / 2;
                let len = ((dx as f64).hypot(dy as f64)).max(1.0);
                let nx = -(dy as f64) / len;
                let ny = (dx as f64) / len;
                let ox = (nx * (inv_half_w as f64 + 6.0)).round() as i32;
                let oy = (ny * 14.0).round() as i32;
                candidates.push(LabelCandidate {
                    lx: mx + ox,
                    ly: my + oy + 4,
                    base_cost: seg_cost,
                    host_seg,
                });
                candidates.push(LabelCandidate {
                    lx: mx - ox,
                    ly: my - oy + 4,
                    base_cost: seg_cost + 4,
                    host_seg,
                });
            }
        }

        let best = candidates.into_iter().min_by_key(|cand| {
            score_label_candidate(
                cand,
                inv_half_w,
                clamp_half_w,
                extra_half_h,
                &all_segments,
                &endpoints,
                node_boxes,
                &frames,
                &placed_labels,
                margin_x,
                canvas_margin_y,
            )
        });

        if let Some(best) = best {
            let (lx, ly) = (best.lx, best.ly);
            let x0 = lx - inv_half_w;
            let x1 = lx + inv_half_w;
            let y0 = ly - 11 - extra_half_h;
            let y1 = ly + 3 + extra_half_h;
            label_overrides.insert(rel_idx, (lx, ly));
            label_boxes.insert(
                gl_edge.id.clone(),
                Rect::new(
                    x0 as f64,
                    y0 as f64,
                    ((x1 - x0).max(1)) as f64,
                    ((y1 - y0).max(1)) as f64,
                ),
            );
            placed_labels.push(PlacedRect { x0, y0, x1, y1 });
        }
    }

    UsecaseLabelPlacement {
        label_overrides,
        label_boxes,
    }
}

#[allow(clippy::too_many_arguments)]
fn score_label_candidate(
    cand: &LabelCandidate,
    inv_half_w: i32,
    clamp_half_w: i32,
    extra_half_h: i32,
    all_segments: &[Seg],
    endpoints: &[(i32, i32); 2],
    node_boxes: &BTreeMap<String, ClassNodeBox>,
    frames: &[ClassGroupFrameRect],
    placed_labels: &[PlacedRect],
    margin_x: i32,
    canvas_margin_y: i32,
) -> i32 {
    let (cx, cy, host_seg) = (cand.lx, cand.ly, cand.host_seg);
    let mut cost = cand.base_cost;
    let x0 = cx - inv_half_w;
    let x1 = cx + inv_half_w;
    let y0 = cy - 11 - extra_half_h;
    let y1 = cy + 3 + extra_half_h;

    // Keep inside top and left canvas bounds so `class_relations` clamps are no-ops.
    if cy < canvas_margin_y + 4 {
        cost += 50_000;
    }
    if cx - inv_half_w.max(clamp_half_w) < margin_x + 8 {
        cost += 20_000;
    }

    // Hard penalty: stroke intersects or grazes label bounding box (2 px stroke => pad 1).
    for &(a, b) in all_segments {
        if segment_intersects_box(a, b, x0 - 1, y0 - 1, x1 + 1, y1 + 1) {
            cost += 100_000;
        } else if (a, b) != host_seg
            && (b, a) != host_seg
            && segment_intersects_box(a, b, x0 - 6, y0 - 6, x1 + 6, y1 + 6)
        {
            // Mild preference for extra breathing room from nearby non-host elbows/strokes.
            cost += 18;
        }
    }

    // Hard penalty: overlaps any node box (mirrors `class_nudge_label_y_with_frames`).
    for nb in node_boxes.values() {
        let bx0 = nb.x;
        let by0 = nb.y;
        let bx1 = nb.x + nb.w;
        let by1 = nb.y + nb.h;
        if x1 + 2 >= bx0 && x0 - 2 <= bx1 && y1 + 2 >= by0 && y0 - 2 <= by1 {
            cost += 80_000;
        }
    }

    // Hard penalty: overlaps any group frame header band (mirrors `class_nudge_label_y_with_frames`).
    for fr in frames {
        let header_top = fr.y;
        let header_bot = fr.y + fr.label_header;
        let lx_lo = cx - inv_half_w.max(clamp_half_w);
        let lx_hi = cx + inv_half_w.max(clamp_half_w);
        if lx_hi >= fr.x && lx_lo <= fr.x + fr.w && cy + 2 >= header_top && cy - 14 <= header_bot {
            cost += 70_000;
        }
        // Medium penalty: crosses a frame's left, right, or bottom dashed border.
        let vertical_span = y1 >= fr.y && y0 <= fr.y + fr.h;
        if vertical_span
            && ((x0 - 3 <= fr.x && x1 + 3 >= fr.x)
                || (x0 - 3 <= fr.x + fr.w && x1 + 3 >= fr.x + fr.w))
        {
            cost += 4_000;
        }
        let horiz_span = x1 >= fr.x && x0 <= fr.x + fr.w;
        if horiz_span && y0 - 3 <= fr.y + fr.h && y1 + 3 >= fr.y + fr.h {
            cost += 4_000;
        }
    }

    // Hard penalty: collides with another already-placed edge label.
    for other in placed_labels {
        if x1 + 4 >= other.x0 && x0 - 4 <= other.x1 && y1 + 3 >= other.y0 && y0 - 3 <= other.y1 {
            cost += 60_000;
        }
    }

    // Small penalty: very close to an edge endpoint / arrowhead marker zone.
    for &(ex, ey) in endpoints {
        if ex >= x0 - 6 && ex <= x1 + 6 && ey >= y0 - 8 && ey <= y1 + 8 {
            cost += 1_500;
        }
    }

    cost
}

fn segment_intersects_box(
    a: (i32, i32),
    b: (i32, i32),
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
) -> bool {
    let sx0 = a.0.min(b.0);
    let sx1 = a.0.max(b.0);
    let sy0 = a.1.min(b.1);
    let sy1 = a.1.max(b.1);
    if sx1 < x0 || sx0 > x1 || sy1 < y0 || sy0 > y1 {
        return false;
    }
    if a.0 == b.0 || a.1 == b.1 {
        return true;
    }
    // Sample diagonal segment finely.
    (0..=16).any(|k| {
        let px = a.0 + ((b.0 - a.0) * k) / 16;
        let py = a.1 + ((b.1 - a.1) * k) / 16;
        px >= x0 && px <= x1 && py >= y0 && py <= y1
    })
}
