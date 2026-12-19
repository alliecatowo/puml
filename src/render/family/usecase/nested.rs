use std::collections::{BTreeMap, BTreeSet};

use super::super::group_frames::{
    RenderGroupFrame, CLASS_GROUP_BASE_PAD, CLASS_GROUP_DEPTH_OUTSET, CLASS_GROUP_LABEL_GAP,
    CLASS_GROUP_TAB_HEIGHT,
};
use super::ordering::compute_dag_ranks;

/// Vertical step from a parent frame's top edge to its direct child frames' top
/// edge (`CLASS_GROUP_TAB_HEIGHT + 12 = 36`, matching `2 * CLASS_GROUP_DEPTH_OUTSET`
/// so parent/child top coordinates align cleanly at every nesting depth).
const NESTED_CHILD_TOP_OFFSET: i32 = CLASS_GROUP_TAB_HEIGHT + 12;
const NESTED_SIBLING_BASE_GAP: i32 = 36;
const DIRECT_BELOW_CHILDREN_BASE_GAP: i32 = 34;
const DIRECT_BELOW_CHILDREN_LABELED_GAP: i32 = 54;
const ROW_GAP_PLAIN: i32 = 36;
const ROW_GAP_LABELED: i32 = 60;

/// Measured recursive layout plan for a nested usecase group subtree (arbitrary
/// depth, 1+ child sub-frames, and optional direct parent members placed cleanly
/// below the tallest child sub-frame).
#[derive(Debug, Clone)]
pub(super) struct NestedGroupPlan {
    pub(super) frame_w: i32,
    pub(super) frame_h: i32,
    pad: i32,
    label_header: i32,
    children: Vec<NestedGroupPlan>,
    sibling_gaps: Vec<i32>,
    children_inner_w: i32,
    max_child_h: i32,
    direct_nodes: Vec<String>,
    direct_top_gap: i32,
}

/// Returns `true` when `child_scope` is an immediate child of `parent_scope`
/// (`"{parent_scope}::{leaf}"` with no further `"::"` segments).
pub(super) fn is_direct_child_scope(parent_scope: &str, child_scope: &str) -> bool {
    child_scope
        .strip_prefix(parent_scope)
        .and_then(|rest| rest.strip_prefix("::"))
        .is_some_and(|rest| !rest.is_empty() && !rest.contains("::"))
}

/// Returns direct non-empty child sub-frames of `frame` (containing at least one
/// non-external-actor node present in `decl_order`).
pub(super) fn direct_nonempty_children<'a>(
    frame: &RenderGroupFrame,
    group_frames: &'a [RenderGroupFrame],
    decl_set: &BTreeSet<&str>,
    external_actors: &BTreeSet<String>,
) -> Vec<&'a RenderGroupFrame> {
    group_frames
        .iter()
        .filter(|gf| {
            gf.depth == frame.depth + 1
                && is_direct_child_scope(&frame.scope, &gf.scope)
                && gf
                    .member_ids
                    .iter()
                    .any(|id| decl_set.contains(id.as_str()) && !external_actors.contains(id))
        })
        .collect()
}

/// Recursively measure a group frame subtree bottom-up, computing exact widths
/// and heights for all child sub-frames (side-by-side) and any direct members
/// belonging to `frame` itself (stacked cleanly below the tallest child).
#[allow(clippy::too_many_arguments)]
pub(super) fn measure_nested_group(
    frame: &RenderGroupFrame,
    group_frames: &[RenderGroupFrame],
    max_group_depth: usize,
    decl_order: &[String],
    decl_set: &BTreeSet<&str>,
    dim_map: &BTreeMap<String, (i32, i32)>,
    external_actors: &BTreeSet<String>,
    non_actor_edges: &[(String, String, i32)],
) -> NestedGroupPlan {
    let depth_outset =
        (max_group_depth.saturating_sub(frame.depth) as i32) * CLASS_GROUP_DEPTH_OUTSET;
    let pad = CLASS_GROUP_BASE_PAD + depth_outset;
    let label_header = CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP + depth_outset;
    let min_header_w = ((frame.display_label().chars().count() as i32) * 8 + 32).max(80);

    let raw_children = direct_nonempty_children(frame, group_frames, decl_set, external_actors);
    let ordered_children = order_child_subframes(&raw_children, non_actor_edges);

    let mut child_member_set: BTreeSet<&str> = BTreeSet::new();
    for ch in &ordered_children {
        for mid in &ch.member_ids {
            child_member_set.insert(mid.as_str());
        }
    }

    let frame_member_set: BTreeSet<&str> = frame.member_ids.iter().map(|s| s.as_str()).collect();
    let raw_direct: Vec<String> = decl_order
        .iter()
        .filter(|id| {
            frame_member_set.contains(id.as_str())
                && !child_member_set.contains(id.as_str())
                && !external_actors.contains(*id)
        })
        .cloned()
        .collect();
    let direct_nodes = order_direct_stack(&raw_direct, non_actor_edges);

    let (direct_max_w, direct_block_h) =
        measure_vertical_stack(&direct_nodes, dim_map, non_actor_edges);

    if ordered_children.is_empty() {
        let frame_w = (direct_max_w + pad * 2).max(min_header_w);
        let frame_h = pad + label_header + direct_block_h + pad;
        return NestedGroupPlan {
            frame_w,
            frame_h,
            pad,
            label_header,
            children: Vec::new(),
            sibling_gaps: Vec::new(),
            children_inner_w: 0,
            max_child_h: 0,
            direct_nodes,
            direct_top_gap: 0,
        };
    }

    let child_plans: Vec<NestedGroupPlan> = ordered_children
        .iter()
        .map(|ch| {
            measure_nested_group(
                ch,
                group_frames,
                max_group_depth,
                decl_order,
                decl_set,
                dim_map,
                external_actors,
                non_actor_edges,
            )
        })
        .collect();

    // Compute inter-sibling gap sized for any labeled cross-child edge.
    let child_sets: Vec<BTreeSet<&str>> = ordered_children
        .iter()
        .map(|ch| ch.member_ids.iter().map(|s| s.as_str()).collect())
        .collect();
    let mut sibling_gaps = Vec::with_capacity(child_plans.len().saturating_sub(1));
    for i in 0..child_plans.len().saturating_sub(1) {
        let mut max_lbl_px = 0;
        for (u, v, lbl_px) in non_actor_edges {
            if *lbl_px <= 0 {
                continue;
            }
            let cross = (child_sets[i].contains(u.as_str())
                && child_sets[i + 1].contains(v.as_str()))
                || (child_sets[i + 1].contains(u.as_str()) && child_sets[i].contains(v.as_str()));
            if cross {
                max_lbl_px = max_lbl_px.max(*lbl_px);
            }
        }
        let gap = if max_lbl_px > 0 {
            (max_lbl_px + 44).max(88)
        } else {
            NESTED_SIBLING_BASE_GAP
        };
        sibling_gaps.push(gap);
    }

    let children_inner_w: i32 =
        child_plans.iter().map(|p| p.frame_w).sum::<i32>() + sibling_gaps.iter().sum::<i32>();
    let max_child_h: i32 = child_plans.iter().map(|p| p.frame_h).max().unwrap_or(0);

    let has_labeled_child_to_direct = if direct_nodes.is_empty() {
        false
    } else {
        let direct_set: BTreeSet<&str> = direct_nodes.iter().map(|s| s.as_str()).collect();
        non_actor_edges.iter().any(|(u, v, lbl_px)| {
            *lbl_px > 0
                && ((child_member_set.contains(u.as_str()) && direct_set.contains(v.as_str()))
                    || (direct_set.contains(u.as_str()) && child_member_set.contains(v.as_str())))
        })
    };
    let direct_top_gap = if direct_nodes.is_empty() {
        0
    } else if has_labeled_child_to_direct {
        DIRECT_BELOW_CHILDREN_LABELED_GAP
    } else {
        DIRECT_BELOW_CHILDREN_BASE_GAP
    };

    let content_w_for_children = children_inner_w + CLASS_GROUP_DEPTH_OUTSET * 2;
    let content_w_for_direct = if direct_nodes.is_empty() {
        0
    } else {
        direct_max_w + pad * 2
    };
    let frame_w = content_w_for_children
        .max(content_w_for_direct)
        .max(min_header_w);

    let frame_h = if direct_nodes.is_empty() {
        NESTED_CHILD_TOP_OFFSET + max_child_h + CLASS_GROUP_DEPTH_OUTSET
    } else {
        NESTED_CHILD_TOP_OFFSET + max_child_h + direct_top_gap + direct_block_h + pad
    };

    NestedGroupPlan {
        frame_w,
        frame_h,
        pad,
        label_header,
        children: child_plans,
        sibling_gaps,
        children_inner_w,
        max_child_h,
        direct_nodes,
        direct_top_gap,
    }
}

/// Recursively place all nodes in a measured `NestedGroupPlan` inside the frame
/// starting at `(frame_x, frame_y)`. Returns the maximum row index used inside
/// this subtree so parent direct members receive strictly larger row indices.
#[allow(clippy::too_many_arguments)]
pub(super) fn place_nested_group(
    plan: &NestedGroupPlan,
    frame_x: i32,
    frame_y: i32,
    col_idx: usize,
    dim_map: &BTreeMap<String, (i32, i32)>,
    non_actor_edges: &[(String, String, i32)],
    positions: &mut BTreeMap<String, (i32, i32)>,
    node_col: &mut BTreeMap<String, usize>,
    node_row: &mut BTreeMap<String, usize>,
) -> usize {
    let frame_cx = frame_x + plan.frame_w / 2;

    if plan.children.is_empty() {
        let mut cur_y = frame_y + plan.pad + plan.label_header;
        for (ri, id) in plan.direct_nodes.iter().enumerate() {
            let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
            positions.insert(id.clone(), (frame_cx - w / 2, cur_y));
            node_col.insert(id.clone(), col_idx);
            node_row.insert(id.clone(), ri);
            cur_y += h + next_row_gap(id, plan.direct_nodes.get(ri + 1), non_actor_edges);
        }
        return plan.direct_nodes.len();
    }

    let child_y = frame_y + NESTED_CHILD_TOP_OFFSET;
    let mut cur_child_x = frame_x + (plan.frame_w - plan.children_inner_w) / 2;
    let mut max_child_rows = 0usize;

    for (i, child) in plan.children.iter().enumerate() {
        let rows = place_nested_group(
            child,
            cur_child_x,
            child_y,
            col_idx,
            dim_map,
            non_actor_edges,
            positions,
            node_col,
            node_row,
        );
        max_child_rows = max_child_rows.max(rows);
        cur_child_x += child.frame_w;
        if let Some(&gap) = plan.sibling_gaps.get(i) {
            cur_child_x += gap;
        }
    }

    // Place parent's direct members cleanly below the tallest child sub-frame,
    // centered inside the parent frame with strictly distinct row indices.
    let mut cur_y = child_y + plan.max_child_h + plan.direct_top_gap;
    for (i, id) in plan.direct_nodes.iter().enumerate() {
        let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
        positions.insert(id.clone(), (frame_cx - w / 2, cur_y));
        node_col.insert(id.clone(), col_idx);
        node_row.insert(id.clone(), max_child_rows + i);
        cur_y += h + next_row_gap(id, plan.direct_nodes.get(i + 1), non_actor_edges);
    }

    max_child_rows + plan.direct_nodes.len()
}

fn order_child_subframes<'a>(
    children: &[&'a RenderGroupFrame],
    non_actor_edges: &[(String, String, i32)],
) -> Vec<&'a RenderGroupFrame> {
    let n = children.len();
    if n <= 1 {
        return children.to_vec();
    }
    let mut member_to_child: BTreeMap<&str, usize> = BTreeMap::new();
    for (ci, ch) in children.iter().enumerate() {
        for mid in &ch.member_ids {
            member_to_child.insert(mid.as_str(), ci);
        }
    }
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    let mut in_deg = vec![0usize; n];
    for (u, v, _) in non_actor_edges {
        if let (Some(&cu), Some(&cv)) = (
            member_to_child.get(u.as_str()),
            member_to_child.get(v.as_str()),
        ) {
            if cu != cv && adj[cu].insert(cv) {
                in_deg[cv] += 1;
            }
        }
    }
    let mut ready: BTreeSet<usize> = (0..n).filter(|&i| in_deg[i] == 0).collect();
    let mut placed = vec![false; n];
    let mut out = Vec::with_capacity(n);
    while let Some(i) = ready.pop_first() {
        placed[i] = true;
        out.push(children[i]);
        for &j in &adj[i] {
            in_deg[j] = in_deg[j].saturating_sub(1);
            if in_deg[j] == 0 && !placed[j] {
                ready.insert(j);
            }
        }
    }
    for (i, ch) in children.iter().enumerate() {
        if !placed[i] {
            out.push(*ch);
        }
    }
    out
}

fn order_direct_stack(nodes: &[String], non_actor_edges: &[(String, String, i32)]) -> Vec<String> {
    if nodes.len() <= 1 {
        return nodes.to_vec();
    }
    let ranks = compute_dag_ranks(nodes, non_actor_edges);
    let decl_pos: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let mut ordered = nodes.to_vec();
    ordered.sort_by_key(|id| {
        (
            ranks.get(id).copied().unwrap_or(0),
            decl_pos.get(id.as_str()).copied().unwrap_or(0),
        )
    });
    ordered
}

fn measure_vertical_stack(
    nodes: &[String],
    dim_map: &BTreeMap<String, (i32, i32)>,
    non_actor_edges: &[(String, String, i32)],
) -> (i32, i32) {
    if nodes.is_empty() {
        return (0, 0);
    }
    let mut max_w = 0;
    let mut total_h = 0;
    for (i, id) in nodes.iter().enumerate() {
        let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
        max_w = max_w.max(w);
        total_h += h;
        if let Some(next_id) = nodes.get(i + 1) {
            total_h += next_row_gap(id, Some(next_id), non_actor_edges);
        }
    }
    (max_w, total_h)
}

fn next_row_gap(
    cur_id: &str,
    next_id: Option<&String>,
    non_actor_edges: &[(String, String, i32)],
) -> i32 {
    let Some(next_id) = next_id else {
        return 0;
    };
    let next_labeled = non_actor_edges.iter().any(|(u, v, lbl_px)| {
        *lbl_px > 0 && ((u == cur_id && v == next_id) || (u == next_id && v == cur_id))
    });
    if next_labeled {
        ROW_GAP_LABELED
    } else {
        ROW_GAP_PLAIN
    }
}
