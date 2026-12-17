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
