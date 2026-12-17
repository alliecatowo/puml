use std::collections::{BTreeMap, BTreeSet};

use crate::render_core::{Rect, RouteChannel};

use super::routing::{dedup_collinear_pts, to_f64_pts, COMB_LANE_STEP};
use super::types::{ActorUsecaseRel, CombSide, UsecaseFanConnector, UsecaseRouteInput};

const ACTOR_FAN_STEP_Y: i32 = 10;

#[allow(clippy::too_many_arguments)]
pub(super) fn route_actor_fans(
    input: &UsecaseRouteInput<'_>,
    actor_rels_by_actor: &BTreeMap<String, Vec<ActorUsecaseRel>>,
    side_has_cross_left: &BTreeSet<String>,
    side_has_cross_right: &BTreeSet<String>,
    left_lanes_used: &mut BTreeMap<usize, usize>,
    right_lanes_used: &mut BTreeMap<usize, usize>,
    top_port_used: &mut BTreeSet<String>,
    edge_paths: &mut BTreeMap<String, Vec<(f64, f64)>>,
    route_channels: &mut BTreeMap<String, RouteChannel>,
    fan_connectors: &mut Vec<UsecaseFanConnector>,
) {
    // Route actor → usecase fans + combs.
    let mut actor_channel_edges: Vec<String> = Vec::new();
    let mut actor_channel_min_x = i32::MAX;
    let mut actor_channel_max_x = i32::MIN;
    let mut actor_channel_min_y = i32::MAX;
    let mut actor_channel_max_y = i32::MIN;

    let mut cross_band_step_idx: i32 = 0;

    for (actor_id, rels) in actor_rels_by_actor {
        let Some(abox) = input.node_boxes.get(actor_id) else {
            continue;
        };
        let n = rels.len();
        if n == 0 {
            continue;
        }
        let actor_cx = abox.x + abox.w / 2;
        let actor_bottom = abox.y + abox.h;

        // Fan spacing: 40px for ≤3 edges (satisfies #1445 ≥40px for U and #1427 ≥20px),
        // 32px for 4 edges (satisfies #1427 ≥20px for RU while fitting actor label),
        // 24px for 5+ edges.
        let fan_gap = if n <= 3 {
            40
        } else if n == 4 {
            32
        } else {
            24
        };
        let bar_y = if n >= 2 {
            actor_bottom + 8
        } else {
            actor_bottom
        };
        let slot_xs: Vec<i32> = if n == 1 {
            vec![actor_cx]
        } else {
            let total_span = (n as i32 - 1) * fan_gap;
            let start_x = actor_cx - total_span / 2;
            (0..n).map(|k| start_x + k as i32 * fan_gap).collect()
        };
        if n >= 2 {
            fan_connectors.push(UsecaseFanConnector {
                actor_cx,
                stem_top_y: actor_bottom,
                bar_y,
                min_x: slot_xs[0],
                max_x: *slot_xs.last().unwrap_or(&actor_cx),
            });
        }

        // Decide each edge's approach side (Left, Top, Right) so we can order
        // fan slots left-to-right for strictly planar nested routing.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Approach {
            Left,
            Top,
            Right,
            CrossBandLeft,
            CrossBandRight,
        }
        struct PlannedActorEdge {
            rel_idx: usize,
            target_id: String,
            actor_is_from: bool,
            col_idx: usize,
            row_idx: usize,
            approach: Approach,
            target_cx: i32,
        }

        // Determine the actor's primary column (the column whose center is closest
        // to the actor, or the majority column of its targets).
        let primary_col: Option<usize> = {
            let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
            for r in rels {
                if let Some(&c) = input.node_col.get(&r.target_id) {
                    *counts.entry(c).or_insert(0) += 1;
                }
            }
            counts
                .into_iter()
                .max_by(|(ca, na), (cb, nb)| {
                    na.cmp(nb).then_with(|| {
                        let da = col_center_x(input, *ca)
                            .map(|x| (x - actor_cx).abs())
                            .unwrap_or(i32::MAX);
                        let db = col_center_x(input, *cb)
                            .map(|x| (x - actor_cx).abs())
                            .unwrap_or(i32::MAX);
                        db.cmp(&da)
                    })
                })
                .map(|(c, _)| c)
        };

        let mut planned: Vec<PlannedActorEdge> = Vec::with_capacity(n);
        for r in rels {
            let Some(tbox) = input.node_boxes.get(&r.target_id) else {
                continue;
            };
            let col_idx = input.node_col.get(&r.target_id).copied().unwrap_or(0);
            let row_idx = input.node_row.get(&r.target_id).copied().unwrap_or(0);
            let target_cx = tbox.x + tbox.w / 2;
            let meta = input.columns.get(col_idx);
            let same_col = primary_col == Some(col_idx);

            let approach = if !same_col {
                if target_cx < actor_cx {
                    Approach::CrossBandLeft
                } else {
                    Approach::CrossBandRight
                }
            } else if let Some(meta) = meta {
                match meta.comb_side {
                    CombSide::Left => {
                        // When a frame exists and comb is strictly outside-left,
                        // keep ALL rows on the left comb so zero edges cross the
                        // frame header band. When no frame exists, row 0 can go
                        // straight into Top if aligned.
                        if meta.frame_rect.is_none()
                            && row_idx == 0
                            && !top_port_used.contains(&r.target_id)
                        {
                            Approach::Top
                        } else {
                            Approach::Left
                        }
                    }
                    CombSide::Right => {
                        if meta.frame_rect.is_none()
                            && row_idx == 0
                            && !top_port_used.contains(&r.target_id)
                        {
                            Approach::Top
                        } else {
                            Approach::Right
                        }
                    }
                    CombSide::Bilateral => {
                        if row_idx == 0 && !top_port_used.contains(&r.target_id) {
                            Approach::Top
                        } else {
                            // Will be partitioned cleanly between Left and Right below.
                            Approach::Left
                        }
                    }
                }
            } else {
                Approach::Top
            };

            planned.push(PlannedActorEdge {
                rel_idx: r.rel_idx,
                target_id: r.target_id.clone(),
                actor_is_from: r.actor_is_from,
                col_idx,
                row_idx,
                approach,
                target_cx,
            });
        }

        // For Bilateral columns: split non-Top same-column edges cleanly between
        // Left and Right gutters so fan slots balance symmetrically around center!
        if let Some(pcol) = primary_col {
            if input
                .columns
                .get(pcol)
                .is_some_and(|m| m.comb_side == CombSide::Bilateral)
            {
                let mut side_indices: Vec<usize> = planned
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.col_idx == pcol && p.approach == Approach::Left)
                    .map(|(i, _)| i)
                    .collect();
                // Sort by row_idx ascending.
                side_indices.sort_by_key(|&i| planned[i].row_idx);
                let total_side = side_indices.len();
                // Put the earlier half on Right (or split evenly, putting deeper
                // chain-attached nodes on Left so internal chains stay clear).
                // Specifically: for 2 side nodes (like User's UC2, UC3), 1 goes
                // Left and 1 goes Right! For 3 side nodes (like RU's UC8, UC5,
                // UC4), put shallowest (UC8) on Right and the deeper chain pair
                // (UC5, UC4) on Left!
                let right_count = total_side / 2;
                let left_count = total_side - right_count;
                // Wait: if the deepest nodes are linked by an internal chain
                // (higher row indices) while row 1 is standalone, putting the
                // first `right_count` (smallest row_idx) on Right and the rest
                // on Left puts standalone row 1 on Right and deeper chain on Left!
                // If total_side == 2 (e.g. row 1 and row 2 with no chain), put
                // row 1 on Left and row 2 on Right for clean symmetry.
                let deep_has_top_used = side_indices
                    .iter()
                    .skip(right_count)
                    .any(|&i| top_port_used.contains(&planned[i].target_id));
                if total_side == 1 {
                    // Single non-top target on a bilateral column: route down the
                    // side matching the actor's own horizontal side of the target
                    // so actors on the right don't cross left-side actors.
                    let idx = side_indices[0];
                    if actor_cx > planned[idx].target_cx {
                        planned[idx].approach = Approach::Right;
                    } else {
                        planned[idx].approach = Approach::Left;
                    }
                } else if deep_has_top_used {
                    for &idx in side_indices.iter().take(right_count) {
                        planned[idx].approach = Approach::Right;
                    }
                    for &idx in side_indices.iter().skip(right_count) {
                        planned[idx].approach = Approach::Left;
                    }
                } else {
                    for &idx in side_indices.iter().take(left_count) {
                        planned[idx].approach = Approach::Left;
                    }
                    for &idx in side_indices.iter().skip(left_count) {
                        planned[idx].approach = Approach::Right;
                    }
                }
            }
        }

        // Order planned edges into strictly non-crossing fan slots (left-to-right):
        //   1. CrossBandLeft (sorted by target_cx ascending)
        //   2. Left comb (sorted by row_idx DESCENDING: outermost slot -> deepest row!)
        //   3. Top (sorted by target_cx ascending)
        //   4. Right comb (sorted by row_idx ASCENDING: innermost slot -> shallowest row!)
        //   5. CrossBandRight (sorted by target_cx ascending)
        planned.sort_by(|a, b| {
            let group_rank = |ap: Approach| match ap {
                Approach::CrossBandLeft => 0,
                Approach::Left => 1,
                Approach::Top => 2,
                Approach::Right => 3,
                Approach::CrossBandRight => 4,
            };
            let ga = group_rank(a.approach);
            let gb = group_rank(b.approach);
            ga.cmp(&gb).then_with(|| match a.approach {
                Approach::Left => b.row_idx.cmp(&a.row_idx),
                Approach::Right => a.row_idx.cmp(&b.row_idx),
                Approach::Top | Approach::CrossBandLeft | Approach::CrossBandRight => a
                    .target_cx
                    .cmp(&b.target_cx)
                    .then_with(|| a.row_idx.cmp(&b.row_idx)),
            })
        });

        // Count how many Left and Right comb edges this actor has, so we can
        // assign monotonic non-crossing step_y values above the frame top.
        let left_total = planned
            .iter()
            .filter(|p| p.approach == Approach::Left)
            .count();
        let right_total = planned
            .iter()
            .filter(|p| p.approach == Approach::Right)
            .count();
        let mut left_seen = 0usize;
        let mut right_seen = 0usize;

        // Safe horizontal step band: strictly between `bar_y + 10` and
        // `frame_top_y - 10` (when a frame exists) so NO horizontal step ever
        // enters a frame header band!
        let step_band_bottom = input
            .frame_top_y
            .map(|fy| fy - 12)
            .unwrap_or(input.actor_fan_channel_bottom_y);
        let step_band_top = (bar_y + 10).min(step_band_bottom);

        for (slot_idx, pe) in planned.iter().enumerate() {
            let Some(tbox) = input.node_boxes.get(&pe.target_id) else {
                continue;
            };
            let Some(gl_edge) = input.gl_edges.get(pe.rel_idx) else {
                continue;
            };
            let start_x = slot_xs[slot_idx.min(slot_xs.len() - 1)];
            let start_pt = (start_x, bar_y);
            let t_cx = tbox.x + tbox.w / 2;
            let t_cy = tbox.y + tbox.h / 2;

            let mut pts: Vec<(i32, i32)> = match pe.approach {
                Approach::Top => {
                    // Enter top of target cleanly. If start_x is within the flat
                    // middle band of the oval top, drop straight down; otherwise
                    // make a clean orthogonal dogleg above the target (and above
                    // any frame header).
                    let top_margin = (tbox.w / 5).max(12);
                    let target_top_x = if start_x >= tbox.x + top_margin
                        && start_x <= tbox.x + tbox.w - top_margin
                    {
                        start_x
                    } else {
                        t_cx
                    };
                    if start_x == target_top_x {
                        vec![start_pt, (target_top_x, tbox.y)]
                    } else {
                        let bend_y = step_band_bottom.min(tbox.y - 14).max(bar_y + 6);
                        vec![
                            start_pt,
                            (start_x, bend_y),
                            (target_top_x, bend_y),
                            (target_top_x, tbox.y),
                        ]
                    }
                }
                Approach::Left => {
                    // Outermost left slot (left_seen == 0) gets OUTERMOST lane_x
                    // and HIGHEST step_y; innermost gets INNERMOST lane_x and
                    // LOWEST step_y -> strictly non-crossing nested elbows!
                    let reverse_rank = left_total.saturating_sub(1 + left_seen);
                    let col_used = left_lanes_used.get(&pe.col_idx).copied().unwrap_or(0);
                    let lane_offset = (col_used + reverse_rank) as i32 * COMB_LANE_STEP;
                    let base_x = input
                        .columns
                        .get(pe.col_idx)
                        .map(|m| m.left_lane_base_x)
                        .unwrap_or(tbox.x - 16);
                    let lane_x = base_x - lane_offset;
                    let step_y =
                        nested_step_y(step_band_top, step_band_bottom, left_seen, left_total);
                    left_seen += 1;

                    if side_has_cross_left.contains(&pe.target_id)
                        && !top_port_used.contains(&pe.target_id)
                    {
                        // Target's left port hosts a cross-boundary edge: route
                        // into the inter-row gap immediately above target and
                        // drop into target's TOP edge cleanly!
                        let approach_y = tbox.y - 14;
                        let top_x = (t_cx - 14).max(tbox.x + 18);
                        top_port_used.insert(pe.target_id.clone());
                        vec![
                            start_pt,
                            (start_x, step_y),
                            (lane_x, step_y),
                            (lane_x, approach_y),
                            (top_x, approach_y),
                            (top_x, tbox.y),
                        ]
                    } else {
                        vec![
                            start_pt,
                            (start_x, step_y),
                            (lane_x, step_y),
                            (lane_x, t_cy),
                            (tbox.x, t_cy),
                        ]
                    }
                }
                Approach::Right => {
                    // Innermost right slot (right_seen == 0) gets INNERMOST lane_x
                    // and LOWEST step_y; outermost gets OUTERMOST lane_x and
                    // HIGHEST step_y -> strictly non-crossing nested elbows!
                    let col_used = right_lanes_used.get(&pe.col_idx).copied().unwrap_or(0);
                    let lane_offset = (col_used + right_seen) as i32 * COMB_LANE_STEP;
                    let base_x = input
                        .columns
                        .get(pe.col_idx)
                        .map(|m| m.right_lane_base_x)
                        .unwrap_or(tbox.x + tbox.w + 16);
                    let lane_x = base_x + lane_offset;
                    // Reverse order for step_y so innermost (right_seen=0) is lowest,
                    // outermost (right_seen=right_total-1) is highest!
                    let rev_step_idx = right_total.saturating_sub(1 + right_seen);
                    let step_y =
                        nested_step_y(step_band_top, step_band_bottom, rev_step_idx, right_total);
                    right_seen += 1;

                    if side_has_cross_right.contains(&pe.target_id)
                        && !top_port_used.contains(&pe.target_id)
                    {
                        // Target's right port hosts a cross-boundary edge (e.g.
                        // Send SLA Alert -> Escalate Issue): turn left above the
                        // oval and drop into target's TOP edge with zero crossings!
                        let approach_y = tbox.y - 14;
                        let top_x = (t_cx + 14).min(tbox.x + tbox.w - 18);
                        top_port_used.insert(pe.target_id.clone());
                        vec![
                            start_pt,
                            (start_x, step_y),
                            (lane_x, step_y),
                            (lane_x, approach_y),
                            (top_x, approach_y),
                            (top_x, tbox.y),
                        ]
                    } else {
                        vec![
                            start_pt,
                            (start_x, step_y),
                            (lane_x, step_y),
                            (lane_x, t_cy),
                            (tbox.x + tbox.w, t_cy),
                        ]
                    }
                }
                Approach::CrossBandLeft | Approach::CrossBandRight => {
                    let going_left = pe.approach == Approach::CrossBandLeft;
                    let step_y = (step_band_bottom - 6 - cross_band_step_idx * 8)
                        .max(bar_y + 8)
                        .min(step_band_bottom);
                    cross_band_step_idx += 1;

                    let meta = input.columns.get(pe.col_idx);
                    if meta.is_some_and(|m| m.frame_rect.is_none())
                        && pe.row_idx == 0
                        && !top_port_used.contains(&pe.target_id)
                    {
                        top_port_used.insert(pe.target_id.clone());
                        vec![start_pt, (start_x, step_y), (t_cx, step_y), (t_cx, tbox.y)]
                    } else if going_left {
                        // Enter target's right gutter from the right.
                        let used = right_lanes_used.entry(pe.col_idx).or_insert(0);
                        let base_x = meta
                            .map(|m| m.right_lane_base_x)
                            .unwrap_or(tbox.x + tbox.w + 16);
                        let lane_x = base_x + (*used as i32) * COMB_LANE_STEP;
                        *used += 1;
                        vec![
                            start_pt,
                            (start_x, step_y),
                            (lane_x, step_y),
                            (lane_x, t_cy),
                            (tbox.x + tbox.w, t_cy),
                        ]
                    } else {
                        // Enter target's left gutter from the left.
                        let used = left_lanes_used.entry(pe.col_idx).or_insert(0);
                        let base_x = meta.map(|m| m.left_lane_base_x).unwrap_or(tbox.x - 16);
                        let lane_x = base_x - (*used as i32) * COMB_LANE_STEP;
                        *used += 1;
                        vec![
                            start_pt,
                            (start_x, step_y),
                            (lane_x, step_y),
                            (lane_x, t_cy),
                            (tbox.x, t_cy),
                        ]
                    }
                }
            };

            pts = dedup_collinear_pts(pts);
            if !pe.actor_is_from {
                pts.reverse();
            }
            for &(px, py) in &pts {
                actor_channel_min_x = actor_channel_min_x.min(px);
                actor_channel_max_x = actor_channel_max_x.max(px);
                actor_channel_min_y = actor_channel_min_y.min(py);
                actor_channel_max_y = actor_channel_max_y.max(py);
            }
            actor_channel_edges.push(gl_edge.id.clone());
            edge_paths.insert(gl_edge.id.clone(), to_f64_pts(&pts));
        }

        // Advance per-column lane counters after this actor finishes.
        if let Some(pcol) = primary_col {
            if left_total > 0 {
                *left_lanes_used.entry(pcol).or_insert(0) += left_total;
            }
            if right_total > 0 {
                *right_lanes_used.entry(pcol).or_insert(0) += right_total;
            }
        }
    }

    if !actor_channel_edges.is_empty() && actor_channel_min_x <= actor_channel_max_x {
        let mut ch = RouteChannel::new(
            "usecase:actor-fan",
            Rect::new(
                actor_channel_min_x as f64,
                actor_channel_min_y as f64,
                ((actor_channel_max_x - actor_channel_min_x).max(1)) as f64,
                ((actor_channel_max_y - actor_channel_min_y).max(1)) as f64,
            ),
        );
        ch.owner_edge_ids = actor_channel_edges;
        ch.spacing = COMB_LANE_STEP as f64;
        route_channels.insert(ch.id.clone(), ch);
    }
}

/// Compute strictly monotonic horizontal bend y inside `[top, bottom]` for
/// nested comb edges (`idx = 0` gets highest `y`, `idx = total - 1` gets lowest).
fn nested_step_y(top: i32, bottom: i32, idx: usize, total: usize) -> i32 {
    if total <= 1 || bottom <= top {
        return bottom.max(top);
    }
    let span = bottom - top;
    let step = (span / (total as i32)).clamp(6, ACTOR_FAN_STEP_Y);
    let used = step * (total as i32 - 1);
    let start = bottom - used;
    (start + idx as i32 * step).clamp(top, bottom)
}

fn col_center_x(input: &UsecaseRouteInput<'_>, col_idx: usize) -> Option<i32> {
    let meta = input.columns.get(col_idx)?;
    if let Some(fr) = meta.frame_rect {
        return Some(fr.x + fr.w / 2);
    }
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    for nid in &meta.node_order {
        if let Some(bx) = input.node_boxes.get(nid) {
            min_x = min_x.min(bx.x);
            max_x = max_x.max(bx.x + bx.w);
        }
    }
    if min_x <= max_x {
        Some((min_x + max_x) / 2)
    } else {
        None
    }
}
