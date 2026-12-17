use std::collections::{BTreeMap, BTreeSet};

use super::super::group_frames::{
    RenderGroupFrame, CLASS_GROUP_BASE_PAD, CLASS_GROUP_DEPTH_OUTSET, CLASS_GROUP_LABEL_GAP,
    CLASS_GROUP_TAB_HEIGHT,
};
use super::ordering::{
    align_cross_boundary_row_ys, compute_actor_depths, order_boundary_column_nodes,
    order_sibling_boundaries, place_external_actors_by_barycenter, planar_actor_order,
};
use super::types::{ColumnRouteMeta, CombSide};

// ── Regime 2: Multiple sibling system boundaries (or single boundary w/ ≤1 actor) ─

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_multi_boundary(
    top_frames: &[&RenderGroupFrame],
    group_frames: &[RenderGroupFrame],
    max_group_depth: usize,
    decl_order: &[String],
    dim_map: &BTreeMap<String, (i32, i32)>,
    external_actors: &BTreeSet<String>,
    node_outer_group: &BTreeMap<String, String>,
    actor_children: &BTreeMap<String, Vec<String>>,
    actor_parent: &BTreeMap<String, String>,
    actor_targets: &BTreeMap<String, Vec<String>>,
    non_actor_edges: &[(String, String, bool)],
    margin_x: i32,
    content_top_y: i32,
    positions: &mut BTreeMap<String, (i32, i32)>,
    node_col: &mut BTreeMap<String, usize>,
    node_row: &mut BTreeMap<String, usize>,
    columns: &mut Vec<ColumnRouteMeta>,
    inter_col_gap_x: &mut BTreeMap<(usize, usize), i32>,
) -> i32 {
    // 1. Order sibling boundaries left-to-right by cross-boundary topological flow
    //    (e.g. Customer Portal -> Automation Engine -> Support Console), breaking
    //    ties by declaration order.
    let ordered_frames = order_sibling_boundaries(top_frames, node_outer_group, non_actor_edges);
    let num_frames = ordered_frames.len();
    let scope_to_col: BTreeMap<&str, usize> = ordered_frames
        .iter()
        .enumerate()
        .map(|(i, f)| (f.scope.as_str(), i))
        .collect();

    // Detect cross-boundary edge directions per column.
    let mut has_left_cross = vec![false; num_frames];
    let mut has_right_cross = vec![false; num_frames];
    let mut gap_cross_label_w: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    let mut node_cross_left: BTreeSet<String> = BTreeSet::new();
    let mut node_cross_right: BTreeSet<String> = BTreeSet::new();

    for (u, v, has_lbl) in non_actor_edges {
        let cu = node_outer_group
            .get(u)
            .and_then(|s| scope_to_col.get(s.as_str()).copied());
        let cv = node_outer_group
            .get(v)
            .and_then(|s| scope_to_col.get(s.as_str()).copied());
        if let (Some(c1), Some(c2)) = (cu, cv) {
            if c1 != c2 {
                if c1 < c2 {
                    has_right_cross[c1] = true;
                    has_left_cross[c2] = true;
                    node_cross_right.insert(u.clone());
                    node_cross_left.insert(v.clone());
                } else {
                    has_left_cross[c1] = true;
                    has_right_cross[c2] = true;
                    node_cross_left.insert(u.clone());
                    node_cross_right.insert(v.clone());
                }
                if c1.abs_diff(c2) == 1 {
                    let key = (c1.min(c2), c1.max(c2));
                    let w = if *has_lbl { 92 } else { 44 };
                    gap_cross_label_w
                        .entry(key)
                        .and_modify(|prev| *prev = (*prev).max(w))
                        .or_insert(w);
                }
            }
        }
    }

    // Choose comb side for each boundary column automatically:
    //   - receives on left only (or last of 2+ disconnected frames) -> Right
    //   - sends on right only (or leftmost disconnected) -> Left
    //   - middle frame with both left and right cross edges -> Right
    //     (leftward-connected chains sit in upper rows, rightward-exiting in lower rows)
    let mut col_comb_side: Vec<CombSide> = Vec::with_capacity(num_frames);
    for c in 0..num_frames {
        let side = if has_left_cross[c]
            || (!has_right_cross[c] && num_frames >= 2 && c == num_frames - 1)
        {
            CombSide::Right
        } else {
            CombSide::Left
        };
        col_comb_side.push(side);
    }

    // Collect & order internal nodes for each boundary column.
    let mut col_nodes_list: Vec<Vec<String>> = Vec::with_capacity(num_frames);
    let mut col_frame_widths: Vec<i32> = Vec::with_capacity(num_frames);
    let mut col_comb_lanes: Vec<usize> = Vec::with_capacity(num_frames);

    for (c, frame) in ordered_frames.iter().enumerate() {
        let mset: BTreeSet<&str> = frame.member_ids.iter().map(|s| s.as_str()).collect();
        let raw_members: Vec<String> = decl_order
            .iter()
            .filter(|id| mset.contains(id.as_str()) && !external_actors.contains(*id))
            .cloned()
            .collect();

        let ordered = order_boundary_column_nodes(
            &raw_members,
            non_actor_edges,
            &node_cross_left,
            &node_cross_right,
            has_left_cross[c] && has_right_cross[c],
        );

        let depth_outset =
            (max_group_depth.saturating_sub(frame.depth) as i32) * CLASS_GROUP_DEPTH_OUTSET;
        let pad = CLASS_GROUP_BASE_PAD + depth_outset;
        let min_header_w = ((frame.display_label().chars().count() as i32) * 8 + 32).max(80);
        let max_node_w = ordered
            .iter()
            .map(|id| dim_map.get(id).map_or(120, |d| d.0))
            .max()
            .unwrap_or(120);
        let frame_w = (max_node_w + pad * 2).max(min_header_w);

        // Count how many actor edges enter this column's comb.
        let lanes = actor_targets
            .values()
            .flat_map(|targets| targets.iter())
            .filter(|t| mset.contains(t.as_str()))
            .count();

        col_nodes_list.push(ordered);
        col_frame_widths.push(frame_w);
        col_comb_lanes.push(lanes);
    }

    // Compute vertical starting coordinate of all sibling boundary frames.
    let actor_order = planar_actor_order(decl_order, external_actors, actor_children, actor_parent);
    let actor_depths = compute_actor_depths(&actor_order, actor_parent);
    let max_actor_depth = actor_depths.values().copied().max().unwrap_or(0);
    let actor_row_step = 96;
    let max_actor_h = external_actors
        .iter()
        .map(|id| dim_map.get(id).map_or(64, |d| d.1))
        .max()
        .unwrap_or(64);
    let max_fan = actor_targets.values().map(|v| v.len()).max().unwrap_or(0);
    let actor_to_frame_gap = if external_actors.is_empty() {
        0
    } else {
        (max_fan as i32 * 10 + 30).max(56)
    };
    let computed_frame_top = if external_actors.is_empty() {
        content_top_y + 8
    } else {
        content_top_y + (max_actor_depth as i32) * actor_row_step + max_actor_h + actor_to_frame_gap
    };

    // Place sibling boundary frames side-by-side with guaranteed non-overlapping
    // inter-frame gaps sized for comb lanes + cross-boundary labels!
    let first_left_gutter = if !ordered_frames.is_empty() && col_comb_side[0] == CombSide::Left {
        16 + (col_comb_lanes[0] as i32) * 12 + 12
    } else {
        0
    };
    let mut cur_frame_x = margin_x + first_left_gutter;

    for (c, frame) in ordered_frames.iter().enumerate() {
        let depth_outset =
            (max_group_depth.saturating_sub(frame.depth) as i32) * CLASS_GROUP_DEPTH_OUTSET;
        let pad = CLASS_GROUP_BASE_PAD + depth_outset;
        let label_header = CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP + depth_outset;
        let fw = col_frame_widths[c];
        let col_cx = cur_frame_x + fw / 2;

        // Check if this top-level frame has nested child sub-frames (`depth > 0`).
        let child_frames: Vec<&RenderGroupFrame> = group_frames
            .iter()
            .filter(|gf| {
                gf.depth == frame.depth + 1 && gf.scope.starts_with(&format!("{}::", frame.scope))
            })
            .collect();

        let nodes = &col_nodes_list[c];
        if child_frames.len() >= 2 {
            // Lay out nested sibling sub-frames side-by-side inside this parent frame!
            let inner_pad = CLASS_GROUP_BASE_PAD;
            let inner_header = CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP;
            let mut sub_x = cur_frame_x + pad + inner_pad;
            let sub_y_start = computed_frame_top + pad + label_header + inner_pad + inner_header;
            for sub in &child_frames {
                let sub_set: BTreeSet<&str> = sub.member_ids.iter().map(|s| s.as_str()).collect();
                let sub_nodes: Vec<String> = nodes
                    .iter()
                    .filter(|id| sub_set.contains(id.as_str()))
                    .cloned()
                    .collect();
                let sub_w = sub_nodes
                    .iter()
                    .map(|id| dim_map.get(id).map_or(120, |d| d.0))
                    .max()
                    .unwrap_or(120)
                    .max((sub.display_label().chars().count() as i32) * 8 + 24);
                let sub_cx = sub_x + sub_w / 2;
                let mut sy = sub_y_start;
                for (ri, id) in sub_nodes.iter().enumerate() {
                    let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
                    positions.insert(id.clone(), (sub_cx - w / 2, sy));
                    node_col.insert(id.clone(), c);
                    node_row.insert(id.clone(), ri);
                    sy += h + 34;
                }
                sub_x += sub_w + inner_pad * 2 + 28;
            }
            // Also place any direct members not in child frames below.
            let nested_total_w = (sub_x - cur_frame_x).max(fw);
            let actual_fw = nested_total_w;
            columns.push(ColumnRouteMeta {
                frame_rect: None,
                node_order: nodes.clone(),
                comb_side: col_comb_side[c],
                left_lane_base_x: cur_frame_x - 16,
                right_lane_base_x: cur_frame_x + actual_fw + 16,
            });
            cur_frame_x += actual_fw + 56;
            continue;
        }

        let mut cur_y = computed_frame_top + pad + label_header;
        for (ri, id) in nodes.iter().enumerate() {
            let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
            positions.insert(id.clone(), (col_cx - w / 2, cur_y));
            node_col.insert(id.clone(), c);
            node_row.insert(id.clone(), ri);

            let next_labeled = nodes.get(ri + 1).is_some_and(|next_id| {
                non_actor_edges.iter().any(|(u, v, has_lbl)| {
                    *has_lbl && ((u == id && v == next_id) || (u == next_id && v == id))
                })
            });
            // Keep row rhythm aligned across sibling boundaries so cross-boundary
            // arrows can run straight horizontally!
            let row_gap = if next_labeled { 52 } else { 36 };
            cur_y += h + row_gap;
        }

        columns.push(ColumnRouteMeta {
            frame_rect: None,
            node_order: nodes.clone(),
            comb_side: col_comb_side[c],
            left_lane_base_x: cur_frame_x - 16,
            right_lane_base_x: cur_frame_x + fw + 16,
        });

        if c + 1 < num_frames {
            let right_comb_space = if col_comb_side[c] == CombSide::Right {
                16 + (col_comb_lanes[c] as i32) * 12 + 12
            } else {
                0
            };
            let next_left_comb_space = if col_comb_side[c + 1] == CombSide::Left {
                16 + (col_comb_lanes[c + 1] as i32) * 12 + 12
            } else {
                0
            };
            let cross_w = gap_cross_label_w.get(&(c, c + 1)).copied().unwrap_or(0);
            let gap = (right_comb_space + next_left_comb_space + cross_w + 28).max(56);
            let gap_mid = cur_frame_x
                + fw
                + right_comb_space
                + (gap - right_comb_space - next_left_comb_space) / 2;
            inter_col_gap_x.insert((c, c + 1), gap_mid);
            cur_frame_x += fw + gap;
        } else {
            cur_frame_x += fw;
        }
    }

    // Align cross-boundary partner rows cleanly when a single node in column c
    // connects to a node in column c+1 at a nearby row (e.g. Send SLA Alert at
    // row 2 and Escalate Issue at row 2 share exact same y so the dashed arrow
    // is crisp and horizontal!).
    align_cross_boundary_row_ys(
        &col_nodes_list,
        non_actor_edges,
        node_outer_group,
        &scope_to_col,
        dim_map,
        positions,
    );

    // Place any ungrouped non-actor nodes cleanly to the right of the frames.
    let ungrouped: Vec<String> = decl_order
        .iter()
        .filter(|id| !node_outer_group.contains_key(*id) && !external_actors.contains(*id))
        .cloned()
        .collect();
    if !ungrouped.is_empty() {
        let mut uy = computed_frame_top
            + CLASS_GROUP_BASE_PAD
            + CLASS_GROUP_TAB_HEIGHT
            + CLASS_GROUP_LABEL_GAP;
        let ux = cur_frame_x + 56;
        for (ri, id) in ungrouped.iter().enumerate() {
            let (_w, h) = dim_map.get(id).copied().unwrap_or((140, 48));
            positions.insert(id.clone(), (ux, uy));
            node_col.insert(id.clone(), num_frames);
            node_row.insert(id.clone(), ri);
            uy += h + 32;
        }
    }

    // Place external actors cleanly above their target boundaries.
    let fallback_cx = (margin_x + cur_frame_x) / 2;
    place_external_actors_by_barycenter(
        &actor_order,
        &actor_depths,
        actor_targets,
        dim_map,
        positions,
        margin_x,
        content_top_y,
        actor_row_step,
        fallback_cx,
    );

    computed_frame_top
}
