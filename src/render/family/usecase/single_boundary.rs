use std::collections::{BTreeMap, BTreeSet};

use super::super::group_frames::{
    RenderGroupFrame, CLASS_GROUP_BASE_PAD, CLASS_GROUP_DEPTH_OUTSET, CLASS_GROUP_LABEL_GAP,
    CLASS_GROUP_TAB_HEIGHT,
};
use super::ordering::{compute_actor_depths, order_band_stack_nodes, planar_actor_order};
use super::types::{ColumnRouteMeta, CombSide};

// ── Regime 3: Single system boundary with planar actor-band partition ─────────

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_single_boundary_banded(
    frame: &RenderGroupFrame,
    max_group_depth: usize,
    decl_order: &[String],
    dim_map: &BTreeMap<String, (i32, i32)>,
    external_actors: &BTreeSet<String>,
    actor_children: &BTreeMap<String, Vec<String>>,
    actor_parent: &BTreeMap<String, String>,
    actor_targets: &BTreeMap<String, Vec<String>>,
    target_actors: &BTreeMap<String, Vec<String>>,
    non_actor_edges: &[(String, String, i32)],
    margin_x: i32,
    content_top_y: i32,
    positions: &mut BTreeMap<String, (i32, i32)>,
    node_col: &mut BTreeMap<String, usize>,
    node_row: &mut BTreeMap<String, usize>,
    columns: &mut Vec<ColumnRouteMeta>,
    inter_col_gap_x: &mut BTreeMap<(usize, usize), i32>,
) -> i32 {
    let actor_order = planar_actor_order(decl_order, external_actors, actor_children, actor_parent);
    let actor_depths = compute_actor_depths(&actor_order, actor_parent);
    let max_actor_depth = actor_depths.values().copied().max().unwrap_or(0);

    // Map each actor to its band index.
    let actor_band_idx: BTreeMap<String, usize> = actor_order
        .iter()
        .enumerate()
        .map(|(i, a)| (a.clone(), i))
        .collect();

    // Collect member nodes of this boundary in declaration order.
    let member_set: BTreeSet<&str> = frame.member_ids.iter().map(|s| s.as_str()).collect();
    let members: Vec<String> = decl_order
        .iter()
        .filter(|id| member_set.contains(id.as_str()) && !external_actors.contains(*id))
        .cloned()
        .collect();

    // Assign each member node to its primary actor band:
    //  1. Direct actor edge -> actor's band (preferring deepest actor if shared).
    //  2. Orphan usecase (e.g. "Apply Promo Code" extending "Checkout") ->
    //     propagate band from connected usecase neighbors via BFS.
    //  3. Completely isolated -> band 0.
    let mut member_band: BTreeMap<String, usize> = BTreeMap::new();
    for m in &members {
        if let Some(actors) = target_actors.get(m) {
            let best = actors
                .iter()
                .filter_map(|a| actor_band_idx.get(a).map(|&bi| (a, bi)))
                .max_by_key(|(a, bi)| {
                    (actor_depths.get(*a).copied().unwrap_or(0), usize::MAX - *bi)
                });
            if let Some((_, bi)) = best {
                member_band.insert(m.clone(), bi);
            }
        }
    }
    // Propagate bands along intra-boundary edges to orphan usecases.
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (u, v, _) in non_actor_edges {
        if member_set.contains(u.as_str()) && member_set.contains(v.as_str()) {
            adj.entry(u.clone()).or_default().push(v.clone());
            adj.entry(v.clone()).or_default().push(u.clone());
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for m in &members {
            if member_band.contains_key(m) {
                continue;
            }
            if let Some(nbs) = adj.get(m) {
                if let Some(bi) = nbs
                    .iter()
                    .filter_map(|nb| member_band.get(nb))
                    .copied()
                    .next()
                {
                    member_band.insert(m.clone(), bi);
                    changed = true;
                }
            }
        }
    }
    for m in &members {
        member_band.entry(m.clone()).or_insert(0);
    }

    // Group members by band and compute a clean vertical stack order per band:
    // standalone actor-connected leaves first (row 0 = top-entry target), then
    // internal dependency chains ordered top-to-bottom by local DAG rank so
    // <<extend>> / <<include>> arrows drop straight down!
    let band_count = actor_order.len().max(1);
    let mut band_nodes: Vec<Vec<String>> = vec![Vec::new(); band_count];
    for m in &members {
        let bi = member_band.get(m).copied().unwrap_or(0).min(band_count - 1);
        band_nodes[bi].push(m.clone());
    }
    for (bi, nodes) in band_nodes.iter_mut().enumerate() {
        *nodes = order_band_stack_nodes(nodes, non_actor_edges, target_actors, actor_order.get(bi));
    }

    // Compute per-band comb side & required widths.
    // Band 0 uses Outside-Left comb so NO vertical arrow ever slices across the
    // frame's top-left header tab!
    let depth_outset =
        (max_group_depth.saturating_sub(frame.depth) as i32) * CLASS_GROUP_DEPTH_OUTSET;
    let frame_pad = CLASS_GROUP_BASE_PAD + depth_outset;
    let label_header = CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP + depth_outset;

    let mut band_comb_sides: Vec<CombSide> = Vec::with_capacity(band_count);
    let mut band_left_pad: Vec<i32> = Vec::with_capacity(band_count);
    let mut band_right_pad: Vec<i32> = Vec::with_capacity(band_count);
    let mut band_oval_w: Vec<i32> = Vec::with_capacity(band_count);

    for (bi, nodes) in band_nodes.iter().enumerate() {
        let actor_w = actor_order
            .get(bi)
            .and_then(|a| dim_map.get(a))
            .map_or(110, |d| d.0);
        let fan_n = actor_order
            .get(bi)
            .and_then(|a| actor_targets.get(a))
            .map_or(0, |v| v.len());
        let fan_span = if fan_n <= 1 {
            0
        } else {
            let fg = if fan_n <= 3 {
                40
            } else if fan_n == 4 {
                32
            } else {
                24
            };
            (fan_n as i32 - 1) * fg
        };
        let max_uc_w = nodes
            .iter()
            .map(|id| dim_map.get(id).map_or(120, |d| d.0))
            .max()
            .unwrap_or(0);
        let oval_w = max_uc_w.max(actor_w).max(fan_span + 20);
        band_oval_w.push(oval_w);

        let side = if bi == 0 && fan_n >= 1 {
            CombSide::Left
        } else {
            CombSide::Bilateral
        };
        band_comb_sides.push(side);

        let (lp, rp) = match side {
            CombSide::Left => {
                // Comb sits OUTSIDE frame left border -> no interior left padding needed.
                (0, 12)
            }
            CombSide::Right => (12, 0),
            CombSide::Bilateral => {
                let side_edges = fan_n.saturating_sub(1);
                let left_lanes = side_edges.div_ceil(2);
                let right_lanes = side_edges / 2;
                let lp = if left_lanes > 0 {
                    18 + (left_lanes as i32) * 12
                } else {
                    10
                };
                let rp = if right_lanes > 0 {
                    18 + (right_lanes as i32) * 12
                } else {
                    10
                };
                (lp, rp)
            }
        };
        band_left_pad.push(lp);
        band_right_pad.push(rp);
    }

    // Reserve outside-left margin for band 0's comb lanes so shift_x stays minimal.
    let outer_left_lanes = actor_order
        .first()
        .and_then(|a| actor_targets.get(a))
        .map_or(0, |v| v.len());
    let outer_left_gutter = if outer_left_lanes > 0 {
        16 + (outer_left_lanes as i32) * 12 + 12
    } else {
        0
    };

    // Vertical layout: external actor hierarchy above, boundary frame cleanly below.
    let actor_row_step = 96;
    let max_actor_h = external_actors
        .iter()
        .map(|id| dim_map.get(id).map_or(64, |d| d.1))
        .max()
        .unwrap_or(64);
    let max_fan = actor_targets.values().map(|v| v.len()).max().unwrap_or(0);
    let actor_to_frame_gap = (max_fan as i32 * 10 + 42).max(60);
    let lowest_actor_bottom =
        content_top_y + (max_actor_depth as i32) * actor_row_step + max_actor_h;
    let computed_frame_top = lowest_actor_bottom + actor_to_frame_gap;
    let content_start_y = computed_frame_top + frame_pad + label_header;

    // Place bands left-to-right inside the single frame.
    let band_gap = 28;
    let mut cur_x = margin_x + outer_left_gutter + frame_pad;
    let mut band_centers: Vec<i32> = Vec::with_capacity(band_count);

    for bi in 0..band_count {
        let lp = band_left_pad[bi];
        let rp = band_right_pad[bi];
        let ow = band_oval_w[bi];
        let band_oval_left = cur_x + lp;
        let band_cx = band_oval_left + ow / 2;
        band_centers.push(band_cx);

        let mut cur_y = content_start_y;
        let nodes = &band_nodes[bi];
        for (ri, id) in nodes.iter().enumerate() {
            let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
            let nx = band_cx - w / 2;
            positions.insert(id.clone(), (nx, cur_y));
            node_col.insert(id.clone(), bi);
            node_row.insert(id.clone(), ri);

            // Check if next node in this band shares a labeled edge with this node.
            let next_labeled = nodes.get(ri + 1).is_some_and(|next_id| {
                non_actor_edges.iter().any(|(u, v, lbl_px)| {
                    *lbl_px > 0 && ((u == id && v == next_id) || (u == next_id && v == id))
                })
            });
            let row_gap = if next_labeled { 64 } else { 32 };
            cur_y += h + row_gap;
        }

        let min_oval_x = nodes
            .iter()
            .filter_map(|id| positions.get(id).map(|(x, _)| *x))
            .min()
            .unwrap_or(band_oval_left);
        let max_oval_r = nodes
            .iter()
            .filter_map(|id| {
                positions
                    .get(id)
                    .map(|(x, _)| *x + dim_map.get(id).map_or(120, |d| d.0))
            })
            .max()
            .unwrap_or(band_oval_left + ow);

        columns.push(ColumnRouteMeta {
            frame_rect: None,
            node_order: nodes.clone(),
            comb_side: band_comb_sides[bi],
            left_lane_base_x: min_oval_x - 18,
            right_lane_base_x: max_oval_r + 18,
        });

        let band_right = cur_x + lp + ow + rp;
        if bi + 1 < band_count {
            inter_col_gap_x.insert((bi, bi + 1), band_right + band_gap / 2);
        }
        cur_x = band_right + band_gap;
    }

    // Place each external actor centered cleanly above its own band at its
    // generalization depth row!
    for (bi, actor_id) in actor_order.iter().enumerate() {
        let (aw, _ah) = dim_map.get(actor_id).copied().unwrap_or((100, 64));
        let depth = actor_depths.get(actor_id).copied().unwrap_or(0);
        let cx = band_centers[bi];
        let ay = content_top_y + depth as i32 * actor_row_step;
        positions.insert(actor_id.clone(), (cx - aw / 2, ay));
    }

    // Place any ungrouped non-actor nodes (e.g. external Notes) cleanly to the right.
    let ungrouped: Vec<String> = decl_order
        .iter()
        .filter(|id| !member_set.contains(id.as_str()) && !external_actors.contains(*id))
        .cloned()
        .collect();
    let mut extra_y = content_start_y;
    let extra_x = cur_x + frame_pad + 32;
    for (ri, id) in ungrouped.iter().enumerate() {
        let (_w, h) = dim_map.get(id).copied().unwrap_or((140, 48));
        positions.insert(id.clone(), (extra_x, extra_y));
        node_col.insert(id.clone(), band_count);
        node_row.insert(id.clone(), ri);
        extra_y += h + 32;
    }

    computed_frame_top
}
