use std::collections::{BTreeMap, BTreeSet};

use crate::model::{FamilyNodeKind, FamilyRelationEndpointMarker};
use crate::render::relation::normalize_relation_endpoints;
use crate::render_core::{Rect, RouteChannel};

use super::super::class_types::ClassNodeBox;
use super::actor_comb::route_actor_fans;
use super::link_routing::route_usecase_links;
use super::types::{
    ActorUsecaseRel, OtherRel, UsecaseFanConnector, UsecaseRouteInput, UsecaseRouteOutput,
};

pub(super) const COMB_LANE_STEP: i32 = 12;

pub(super) fn is_actor_node_kind(kind: FamilyNodeKind) -> bool {
    matches!(
        kind,
        FamilyNodeKind::Actor | FamilyNodeKind::BusinessActor | FamilyNodeKind::Person
    )
}

pub(super) fn relation_triangle_parent_child(
    rel_from_id: &str,
    rel_to_id: &str,
    arrow: &crate::model::FamilyRelationArrow,
) -> Option<(String, String)> {
    if matches!(
        arrow.start_marker(),
        Some(FamilyRelationEndpointMarker::Triangle)
    ) {
        Some((rel_from_id.to_string(), rel_to_id.to_string()))
    } else if matches!(
        arrow.end_marker(),
        Some(FamilyRelationEndpointMarker::Triangle)
    ) {
        Some((rel_to_id.to_string(), rel_from_id.to_string()))
    } else {
        None
    }
}

/// Compute clean, non-crossing orthogonal edge paths, actor generalization lines,
/// actor fan connectors, and typed `RouteChannel` metadata for a laid-out
/// usecase diagram.
pub(super) fn route_usecase_edges(input: &UsecaseRouteInput<'_>) -> UsecaseRouteOutput {
    let mut edge_paths: BTreeMap<String, Vec<(f64, f64)>> = BTreeMap::new();
    let mut route_channels: BTreeMap<String, RouteChannel> = BTreeMap::new();
    let mut fan_connectors: Vec<UsecaseFanConnector> = Vec::new();

    // Identify nodes whose left/right sides already host cross-column edges,
    // so actor comb routing avoids colliding with those ports.
    let mut side_has_cross_left: BTreeSet<String> = BTreeSet::new();
    let mut side_has_cross_right: BTreeSet<String> = BTreeSet::new();

    // Classify every relation.

    let mut actor_rels_by_actor: BTreeMap<String, Vec<ActorUsecaseRel>> = BTreeMap::new();
    let mut other_rels: Vec<OtherRel> = Vec::new();

    for (rel_idx, rel) in input.document.relations.iter().enumerate() {
        let Some(gl_edge) = input.gl_edges.get(rel_idx) else {
            continue;
        };
        let from_id = gl_edge.from.clone();
        let to_id = gl_edge.to.clone();
        if from_id == to_id {
            continue;
        }
        let (_, _, norm_arrow) = normalize_relation_endpoints(&rel.from, &rel.to, &rel.arrow);
        let from_is_actor = input
            .node_kind
            .get(&from_id)
            .copied()
            .is_some_and(is_actor_node_kind);
        let to_is_actor = input
            .node_kind
            .get(&to_id)
            .copied()
            .is_some_and(is_actor_node_kind);

        // 1. Actor-to-actor generalization: straight <line> with clean side/top
        //    anchors that avoid parent's downward actor→usecase fan.
        if from_is_actor && to_is_actor {
            if let Some((parent_id, child_id)) =
                relation_triangle_parent_child(&from_id, &to_id, &norm_arrow)
            {
                if let (Some(pbox), Some(cbox)) = (
                    input.node_boxes.get(&parent_id),
                    input.node_boxes.get(&child_id),
                ) {
                    let (p_pt, c_pt) = actor_generalization_anchors(pbox, cbox);
                    let pts = if from_id == parent_id {
                        vec![p_pt, c_pt]
                    } else {
                        vec![c_pt, p_pt]
                    };
                    edge_paths.insert(gl_edge.id.clone(), to_f64_pts(&pts));
                    continue;
                }
            }
        }

        // 2. External actor ↔ non-actor relation: group by actor for planar fan+comb.
        if input.external_actors.contains(&from_id) && !input.external_actors.contains(&to_id) {
            actor_rels_by_actor
                .entry(from_id)
                .or_default()
                .push(ActorUsecaseRel {
                    rel_idx,
                    target_id: to_id,
                    actor_is_from: true,
                });
            continue;
        }
        if input.external_actors.contains(&to_id) && !input.external_actors.contains(&from_id) {
            actor_rels_by_actor
                .entry(to_id)
                .or_default()
                .push(ActorUsecaseRel {
                    rel_idx,
                    target_id: from_id,
                    actor_is_from: false,
                });
            continue;
        }

        // 3. Usecase ↔ usecase (or internal actor / note).
        if let (Some(&fc), Some(&tc)) = (input.node_col.get(&from_id), input.node_col.get(&to_id)) {
            if fc < tc {
                side_has_cross_right.insert(from_id.clone());
                side_has_cross_left.insert(to_id.clone());
            } else if fc > tc {
                side_has_cross_left.insert(from_id.clone());
                side_has_cross_right.insert(to_id.clone());
            }
        }
        other_rels.push(OtherRel {
            rel_idx,
            from_id,
            to_id,
        });
    }

    // Track per-column comb lane allocation so multiple actors targeting the
    // same column never collide on the same vertical lane x.
    let mut left_lanes_used: BTreeMap<usize, usize> = BTreeMap::new();
    let mut right_lanes_used: BTreeMap<usize, usize> = BTreeMap::new();
    let mut top_port_used: BTreeSet<String> = BTreeSet::new();

    // Mark nodes that receive an incoming intra-column vertical edge on their top.
    for r in &other_rels {
        if let (Some(&fc), Some(&tc), Some(&fr), Some(&tr)) = (
            input.node_col.get(&r.from_id),
            input.node_col.get(&r.to_id),
            input.node_row.get(&r.from_id),
            input.node_row.get(&r.to_id),
        ) {
            if fc == tc && tr > fr {
                top_port_used.insert(r.to_id.clone());
            }
        }
    }

    route_actor_fans(
        input,
        &actor_rels_by_actor,
        &side_has_cross_left,
        &side_has_cross_right,
        &mut left_lanes_used,
        &mut right_lanes_used,
        &mut top_port_used,
        &mut edge_paths,
        &mut route_channels,
        &mut fan_connectors,
    );

    route_usecase_links(input, &other_rels, &mut edge_paths, &mut route_channels);

    // Ensure at least one route channel is registered whenever routed edges exist
    // so typed scene invariants (`GeometryMetric::RouteChannels`) always reflect
    // the usecase routing tracks.
    if route_channels.is_empty() && !edge_paths.is_empty() {
        let mut min_x = f64::MAX;
        let mut min_y = f64::MAX;
        let mut max_x = f64::MIN;
        let mut max_y = f64::MIN;
        let mut owners = Vec::new();
        for (eid, pts) in &edge_paths {
            owners.push(eid.clone());
            for &(x, y) in pts {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
        if min_x <= max_x {
            let mut ch = RouteChannel::new(
                "usecase:primary",
                Rect::new(
                    min_x,
                    min_y,
                    (max_x - min_x).max(1.0),
                    (max_y - min_y).max(1.0),
                ),
            );
            ch.owner_edge_ids = owners;
            ch.spacing = COMB_LANE_STEP as f64;
            route_channels.insert(ch.id.clone(), ch);
        }
    }

    // Keep unused parameter warning away if gl_nodes is reserved for future checks.
    let _ = input.gl_nodes;

    UsecaseRouteOutput {
        edge_paths,
        route_channels,
        fan_connectors,
    }
}

/// Choose clean anchors for an actor-to-actor generalization line `(parent, child)`.
///
/// - When `child` sits directly below `parent` (`|dx| <= 12`), use pure vertical
///   ports (`parent.bottom -> child.top`) so vertical 2-actor stacks stay vertical.
/// - When `child` sits in a different horizontal band (`|dx| > 12`), attach at the
///   side of `parent`'s stick-figure torso (`parent.cx ± 18, parent.y + 24`, strictly
///   above `parent.bottom`) to `child`'s top (`child.cx, child.y`) so the diagonal
///   generalization line NEVER crosses `parent`'s downward actor→usecase fan.
fn actor_generalization_anchors(
    parent: &ClassNodeBox,
    child: &ClassNodeBox,
) -> ((i32, i32), (i32, i32)) {
    let p_cx = parent.x + parent.w / 2;
    let c_cx = child.x + child.w / 2;
    let dx = c_cx - p_cx;
    if dx.abs() <= 12 {
        if child.y >= parent.y {
            ((p_cx, parent.y + parent.h), (c_cx, child.y))
        } else {
            ((p_cx, parent.y), (c_cx, child.y + child.h))
        }
    } else if child.y >= parent.y {
        let side_offset = if dx < 0 { -18 } else { 18 };
        // Attach beside the stickman torso (y + 24 is arm/torso midpoint, well
        // above the name label at y + 56 and fan bar at y + 72).
        ((p_cx + side_offset, parent.y + 24), (c_cx, child.y))
    } else {
        let side_offset = if dx < 0 { -18 } else { 18 };
        (
            (p_cx + side_offset, parent.y + 24),
            (c_cx, child.y + child.h),
        )
    }
}

pub(super) fn dedup_collinear_pts(pts: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = Vec::with_capacity(pts.len());
    for pt in pts {
        if out.last().copied() == Some(pt) {
            continue;
        }
        while out.len() >= 2 {
            let a = out[out.len() - 2];
            let b = out[out.len() - 1];
            let collinear_h = a.1 == b.1 && b.1 == pt.1;
            let collinear_v = a.0 == b.0 && b.0 == pt.0;
            if collinear_h || collinear_v {
                out.pop();
            } else {
                break;
            }
        }
        out.push(pt);
    }
    out
}

pub(super) fn to_f64_pts(pts: &[(i32, i32)]) -> Vec<(f64, f64)> {
    pts.iter().map(|&(x, y)| (x as f64, y as f64)).collect()
}

const ACTOR_FAN_STEP_Y: i32 = 10;

/// Compute strictly monotonic horizontal bend y inside `[top, bottom]` for
/// nested comb edges (`idx = 0` gets highest `y`, `idx = total - 1` gets lowest).
pub(super) fn nested_step_y(top: i32, bottom: i32, idx: usize, total: usize) -> i32 {
    if total <= 1 || bottom <= top {
        return bottom.max(top);
    }
    let span = bottom - top;
    let step = (span / (total as i32)).clamp(6, ACTOR_FAN_STEP_Y);
    let used = step * (total as i32 - 1);
    let start = bottom - used;
    (start + idx as i32 * step).clamp(top, bottom)
}

pub(super) fn col_center_x(input: &UsecaseRouteInput<'_>, col_idx: usize) -> Option<i32> {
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

/// Route a Left (`from_left = true`) or Right (`from_left = false`) comb edge
/// into `tbox`, falling back to the opposite outer gutter or top approach if a
/// sibling sub-frame node blocks the horizontal entry segment.
#[allow(clippy::too_many_arguments)]
pub(super) fn route_side_comb_entry(
    input: &UsecaseRouteInput<'_>,
    target_id: &str,
    col_idx: usize,
    from_left: bool,
    start_pt: (i32, i32),
    step_y: i32,
    lane_x: i32,
    tbox: &ClassNodeBox,
    opp_lanes_used: &mut BTreeMap<usize, usize>,
) -> Vec<(i32, i32)> {
    let t_cx = tbox.x + tbox.w / 2;
    let t_cy = tbox.y + tbox.h / 2;
    let entry_x = if from_left { tbox.x } else { tbox.x + tbox.w };
    if !horizontal_entry_blocked(input, target_id, lane_x, entry_x, t_cy) {
        return vec![
            start_pt,
            (start_pt.0, step_y),
            (lane_x, step_y),
            (lane_x, t_cy),
            (entry_x, t_cy),
        ];
    }
    let opp_used = opp_lanes_used.entry(col_idx).or_insert(0);
    let opp_lane_x = if from_left {
        let base = input
            .columns
            .get(col_idx)
            .map(|m| m.right_lane_base_x)
            .unwrap_or(tbox.x + tbox.w + 16);
        base + (*opp_used as i32) * COMB_LANE_STEP
    } else {
        let base = input
            .columns
            .get(col_idx)
            .map(|m| m.left_lane_base_x)
            .unwrap_or(tbox.x - 16);
        base - (*opp_used as i32) * COMB_LANE_STEP
    };
    *opp_used += 1;
    let opp_entry_x = if from_left { tbox.x + tbox.w } else { tbox.x };
    if !horizontal_entry_blocked(input, target_id, opp_lane_x, opp_entry_x, t_cy) {
        vec![
            start_pt,
            (start_pt.0, step_y),
            (opp_lane_x, step_y),
            (opp_lane_x, t_cy),
            (opp_entry_x, t_cy),
        ]
    } else {
        let approach_y = tbox.y - 12;
        vec![
            start_pt,
            (start_pt.0, step_y),
            (lane_x, step_y),
            (lane_x, approach_y),
            (t_cx, approach_y),
            (t_cx, tbox.y),
        ]
    }
}

/// Returns `true` when any distinct node box blocks the horizontal comb entry
/// segment `[x_a, x_b]` at height `y` on its way into `target_id`.
fn horizontal_entry_blocked(
    input: &UsecaseRouteInput<'_>,
    target_id: &str,
    x_a: i32,
    x_b: i32,
    y: i32,
) -> bool {
    let target_box = input.node_boxes.get(target_id);
    let x_lo = x_a.min(x_b);
    let x_hi = x_a.max(x_b);
    input.node_boxes.values().any(|nb| {
        if target_box.is_some_and(|tb| tb.x == nb.x && tb.y == nb.y && tb.w == nb.w && tb.h == nb.h)
        {
            return false;
        }
        nb.y - 2 <= y && nb.y + nb.h + 2 >= y && nb.x < x_hi - 2 && nb.x + nb.w > x_lo + 2
    })
}

/// Refine column comb base x and inter-column gap centers from actual computed
/// group frame borders so comb lanes sit cleanly outside dashed frame borders.
pub(super) fn refine_column_route_meta(
    top_frames: &[&super::super::group_frames::RenderGroupFrame],
    frame_by_scope: &BTreeMap<String, super::super::group_frames::ClassGroupFrameRect>,
    node_outer_group: &BTreeMap<String, String>,
    actor_targets: &BTreeMap<String, Vec<String>>,
    columns: &mut [super::types::ColumnRouteMeta],
    inter_col_gap_x: &mut BTreeMap<(usize, usize), i32>,
    frame_top_y: &mut Option<i32>,
) {
    use super::ordering::count_comb_targets_in_col;
    use super::types::CombSide;

    for col in columns.iter_mut() {
        if let Some(first_node) = col.node_order.first() {
            if let Some(scope) = node_outer_group.get(first_node) {
                col.frame_rect = frame_by_scope.get(scope).copied();
            }
        }
    }
    if top_frames.len() >= 2 {
        for col in columns.iter_mut() {
            if let Some(fr) = col.frame_rect {
                col.left_lane_base_x = fr.x - 16;
                col.right_lane_base_x = fr.x + fr.w + 16;
            }
        }
        for c in 0..columns.len().saturating_sub(1) {
            if let (Some(left_fr), Some(right_fr)) =
                (columns[c].frame_rect, columns[c + 1].frame_rect)
            {
                let left_reserved = if columns[c].comb_side == CombSide::Right {
                    let lanes = count_comb_targets_in_col(&columns[c], actor_targets);
                    16 + (lanes as i32) * 12 + 12
                } else {
                    0
                };
                let right_reserved = if columns[c + 1].comb_side == CombSide::Left {
                    let lanes = count_comb_targets_in_col(&columns[c + 1], actor_targets);
                    16 + (lanes as i32) * 12 + 12
                } else {
                    0
                };
                let lo_x = left_fr.x + left_fr.w + left_reserved;
                let hi_x = right_fr.x - right_reserved;
                inter_col_gap_x.insert((c, c + 1), (lo_x + hi_x) / 2);
            }
        }
    } else if top_frames.len() == 1 {
        if let Some(fr) = frame_by_scope.get(&top_frames[0].scope).copied() {
            *frame_top_y = Some(fr.y);
            if let Some(first_col) = columns.first_mut() {
                if first_col.comb_side == CombSide::Left {
                    first_col.left_lane_base_x = fr.x - 16;
                }
            }
            if let Some(last_col) = columns.last_mut() {
                if last_col.comb_side == CombSide::Right {
                    last_col.right_lane_base_x = fr.x + fr.w + 16;
                }
            }
        }
    }
}
