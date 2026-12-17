use std::collections::{BTreeMap, BTreeSet};

use super::ordering::{
    compute_actor_depths, compute_dag_ranks, place_external_actors_by_barycenter,
    planar_actor_order,
};
use super::types::{ColumnRouteMeta, CombSide};

// ── Regime 1: Free-standing usecase diagrams (no boundary frames) ─────────────

#[allow(clippy::too_many_arguments)]
pub(super) fn layout_unframed_usecase(
    decl_order: &[String],
    dim_map: &BTreeMap<String, (i32, i32)>,
    external_actors: &BTreeSet<String>,
    actor_children: &BTreeMap<String, Vec<String>>,
    actor_parent: &BTreeMap<String, String>,
    actor_targets: &BTreeMap<String, Vec<String>>,
    non_actor_edges: &[(String, String, i32)],
    margin_x: i32,
    content_top_y: i32,
    positions: &mut BTreeMap<String, (i32, i32)>,
    node_col: &mut BTreeMap<String, usize>,
    node_row: &mut BTreeMap<String, usize>,
    columns: &mut Vec<ColumnRouteMeta>,
) {
    let non_actors: Vec<String> = decl_order
        .iter()
        .filter(|id| !external_actors.contains(*id))
        .cloned()
        .collect();

    // Pure actor diagram (no usecases, e.g. `P <|-- C` test): lay out actor tree.
    if non_actors.is_empty() {
        let actor_order =
            planar_actor_order(decl_order, external_actors, actor_children, actor_parent);
        let depths = compute_actor_depths(&actor_order, actor_parent);
        let max_depth = depths.values().copied().max().unwrap_or(0);
        // Group by depth and center each row symmetrically so a 2-actor vertical
        // chain has exact equal center x (`|x1 - x2| == 0`).
        let mut by_depth: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for a in &actor_order {
            by_depth
                .entry(depths.get(a).copied().unwrap_or(0))
                .or_default()
                .push(a.clone());
        }
        let gap_x = 48;
        let row_step = 112;
        let max_row_w = by_depth
            .values()
            .map(|row| {
                let sum_w: i32 = row
                    .iter()
                    .map(|id| dim_map.get(id).map_or(96, |d| d.0))
                    .sum();
                sum_w + (row.len().saturating_sub(1) as i32) * gap_x
            })
            .max()
            .unwrap_or(100);
        for d in 0..=max_depth {
            let Some(row) = by_depth.get(&d) else {
                continue;
            };
            let row_w: i32 = row
                .iter()
                .map(|id| dim_map.get(id).map_or(96, |d| d.0))
                .sum::<i32>()
                + (row.len().saturating_sub(1) as i32) * gap_x;
            let mut x = margin_x + (max_row_w - row_w) / 2;
            let y = content_top_y + d as i32 * row_step;
            for (ci, id) in row.iter().enumerate() {
                let w = dim_map.get(id).map_or(96, |d| d.0);
                positions.insert(id.clone(), (x, y));
                node_col.insert(id.clone(), ci);
                node_row.insert(id.clone(), d);
                x += w + gap_x;
            }
        }
        return;
    }

    // Compute DAG ranks on non-actor nodes.
    let ranks = compute_dag_ranks(&non_actors, non_actor_edges);
    let max_rank = ranks.values().copied().max().unwrap_or(0);
    let mut rank_nodes: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for id in &non_actors {
        rank_nodes
            .entry(ranks.get(id).copied().unwrap_or(0))
            .or_default()
            .push(id.clone());
    }

    let actor_order = planar_actor_order(decl_order, external_actors, actor_children, actor_parent);
    let actor_depths = compute_actor_depths(&actor_order, actor_parent);
    let max_actor_depth = actor_depths.values().copied().max().unwrap_or(0);
    let actor_row_step = 104;
    let max_actor_h = external_actors
        .iter()
        .map(|id| dim_map.get(id).map_or(64, |d| d.1))
        .max()
        .unwrap_or(64);
    let max_fan = actor_targets.values().map(|v| v.len()).max().unwrap_or(0);
    let actor_band_h = if external_actors.is_empty() {
        0
    } else {
        (max_actor_depth as i32) * actor_row_step + max_actor_h + (max_fan as i32 * 10 + 46).max(58)
    };

    // Place non-actor ranks centered horizontally.
    let col_gap = 44;
    let has_labeled_between = |r: usize| -> bool {
        non_actor_edges.iter().any(|(u, v, lbl_px)| {
            *lbl_px > 0 && ranks.get(u).copied() == Some(r) && ranks.get(v).copied() == Some(r + 1)
        })
    };
    let rank_widths: BTreeMap<usize, i32> = rank_nodes
        .iter()
        .map(|(&r, ids)| {
            let sum_w: i32 = ids
                .iter()
                .map(|id| dim_map.get(id).map_or(120, |d| d.0))
                .sum();
            (r, sum_w + (ids.len().saturating_sub(1) as i32) * col_gap)
        })
        .collect();
    let max_uc_w = rank_widths.values().copied().max().unwrap_or(140);
    // Reserve side gutter for multi-rank actor bypasses (e.g. 02_with_actors).
    let side_gutter = if external_actors.is_empty() { 0 } else { 44 };
    let base_x = margin_x + side_gutter;

    let mut cur_y = content_top_y + actor_band_h;
    for r in 0..=max_rank {
        let Some(ids) = rank_nodes.get(&r) else {
            continue;
        };
        let rw = rank_widths.get(&r).copied().unwrap_or(0);
        let mut x = base_x + (max_uc_w - rw) / 2;
        let mut max_h = 46;
        for (ci, id) in ids.iter().enumerate() {
            let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
            positions.insert(id.clone(), (x, cur_y));
            node_col.insert(id.clone(), ci);
            node_row.insert(id.clone(), r);
            x += w + col_gap;
            max_h = max_h.max(h);
        }
        let gap = if has_labeled_between(r) { 74 } else { 44 };
        cur_y += max_h + gap;
    }

    // Build column route metadata for unframed stacks (single-column chain vs multi-col).
    let is_single_col_stack = rank_nodes.values().all(|ids| ids.len() <= 1);
    if is_single_col_stack && !non_actors.is_empty() {
        let min_x = non_actors
            .iter()
            .filter_map(|id| positions.get(id).map(|(x, _)| *x))
            .min()
            .unwrap_or(base_x);
        let max_r = non_actors
            .iter()
            .filter_map(|id| {
                positions
                    .get(id)
                    .map(|(x, _)| *x + dim_map.get(id).map_or(120, |d| d.0))
            })
            .max()
            .unwrap_or(base_x + 120);
        // Re-index all non-actors as col 0 for clean comb routing.
        for (r, id) in non_actors.iter().enumerate() {
            node_col.insert(id.clone(), 0);
            node_row.insert(id.clone(), r);
        }
        columns.push(ColumnRouteMeta {
            frame_rect: None,
            node_order: non_actors.clone(),
            comb_side: if external_actors.len() >= 2 {
                CombSide::Bilateral
            } else {
                CombSide::Left
            },
            left_lane_base_x: min_x - 22,
            right_lane_base_x: max_r + 22,
        });
    } else {
        let max_cols = rank_nodes.values().map(|v| v.len()).max().unwrap_or(1);
        for ci in 0..max_cols {
            let col_nodes: Vec<String> = non_actors
                .iter()
                .filter(|id| node_col.get(*id).copied() == Some(ci))
                .cloned()
                .collect();
            let min_x = col_nodes
                .iter()
                .filter_map(|id| positions.get(id).map(|(x, _)| *x))
                .min()
                .unwrap_or(base_x);
            let max_r = col_nodes
                .iter()
                .filter_map(|id| {
                    positions
                        .get(id)
                        .map(|(x, _)| *x + dim_map.get(id).map_or(120, |d| d.0))
                })
                .max()
                .unwrap_or(base_x + 120);
            columns.push(ColumnRouteMeta {
                frame_rect: None,
                node_order: col_nodes,
                comb_side: CombSide::Bilateral,
                left_lane_base_x: min_x - 18,
                right_lane_base_x: max_r + 18,
            });
        }
    }

    // Place external actors cleanly above the usecases, centered over their targets.
    place_external_actors_by_barycenter(
        &actor_order,
        &actor_depths,
        actor_targets,
        dim_map,
        positions,
        margin_x,
        content_top_y,
        actor_row_step,
        base_x + max_uc_w / 2,
    );
}
