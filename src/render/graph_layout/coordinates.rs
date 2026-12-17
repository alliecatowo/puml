use super::{LayoutOptions, NodeSize};
use crate::render::layout_constants::{
    COMPONENT_BOX_WIDTH, GROUP_COLLISION_MAX_PASSES, GROUP_COLLISION_MIN_GAP, PKG_TAB_HEIGHT,
};
use std::collections::BTreeMap;

pub(super) fn assign_coordinates(
    nodes: &[NodeSize],
    ranks: &BTreeMap<String, usize>,
    rank_order: &BTreeMap<usize, Vec<String>>,
    options: &LayoutOptions,
) -> (BTreeMap<String, (f64, f64)>, f64, f64) {
    let node_by_id: BTreeMap<&str, &NodeSize> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let max_rank = ranks.values().copied().max().unwrap_or(0);

    let rank_width = |ids: &[String]| -> f64 {
        let n_nodes = ids.len() as f64;
        let total_node_w: f64 = ids
            .iter()
            .filter_map(|id| node_by_id.get(id.as_str()))
            .map(|n| n.width)
            .sum();
        total_node_w + (n_nodes - 1.0).max(0.0) * options.node_separation
    };

    let has_groups = nodes.iter().any(|n| n.parent.is_some());
    let wrap_rank_width = options.max_rank_width.unwrap_or(2200.0);
    let min_wrapped_rank_nodes = if options.max_rank_width.is_some() {
        4
    } else {
        8
    };
    let mut visual_rows: Vec<Vec<String>> = Vec::new();
    for r in 0..=max_rank {
        let Some(ids) = rank_order.get(&r) else {
            continue;
        };
        if let Some(max_w) = options.max_rank_width {
            if ids.len() >= min_wrapped_rank_nodes && rank_width(ids) > max_w {
                visual_rows.extend(wrap_rank_balanced(
                    ids,
                    &node_by_id,
                    options.node_separation,
                    max_w,
                ));
            } else {
                visual_rows.push(ids.clone());
            }
        } else if has_groups
            && ids.len() >= min_wrapped_rank_nodes
            && rank_width(ids) > wrap_rank_width
        {
            let mut row: Vec<String> = Vec::new();
            for id in ids {
                let mut candidate = row.clone();
                candidate.push(id.clone());
                if !row.is_empty() && rank_width(&candidate) > wrap_rank_width {
                    visual_rows.push(std::mem::take(&mut row));
                }
                row.push(id.clone());
            }
            if !row.is_empty() {
                visual_rows.push(row);
            }
        } else {
            visual_rows.push(ids.clone());
        }
    }

    // Compute per-visual-row y positions.  Very wide grouped ranks are split
    // into wrapped rows, giving the router real vertical channels instead of
    // one pathological all-in-one-row canvas.
    let mut row_y: Vec<f64> = Vec::with_capacity(visual_rows.len());
    {
        let mut y = options.canvas_margin;
        for ids in &visual_rows {
            row_y.push(y);
            let max_h = ids
                .iter()
                .filter_map(|id| node_by_id.get(id.as_str()))
                .map(|n| n.height)
                .fold(0.0_f64, f64::max);
            y += max_h + options.rank_separation;
        }
    }

    let row_widths: Vec<f64> = visual_rows.iter().map(|ids| rank_width(ids)).collect();
    let max_rank_width = row_widths.iter().cloned().fold(0.0_f64, f64::max);
    // Note: canvas_content_width is recomputed at the bottom after the
    // post-layout group-collision shift, which may extend the canvas right.

    let mut positions: BTreeMap<String, (f64, f64)> = BTreeMap::new();

    for (row_idx, ids) in visual_rows.iter().enumerate() {
        let rw = row_widths[row_idx];
        // Centre this visual row horizontally
        let rank_start_x = options.canvas_margin + (max_rank_width - rw) / 2.0;
        let ry = row_y[row_idx];

        let mut x = rank_start_x;
        for id in ids {
            let w = node_by_id
                .get(id.as_str())
                .map(|n| n.width)
                .unwrap_or(COMPONENT_BOX_WIDTH as f64);
            positions.insert(id.clone(), (x, ry));
            x += w + options.node_separation;
        }
    }

    // ── Post-layout: resolve group-bounds collisions ──────────────────────────
    // When a group has members spanning multiple ranks (e.g. Shared Services
    // with LangSvc at rank N and RenderSupport at rank N+1), its bbox can
    // extend into another group's column at the overlapping rank.  Detect
    // such overlaps and shift the right-side group's members rightward to
    // clear the collision.
    {
        let pad = options.group_padding;
        let label_reserve = options.group_label_reserve.unwrap_or(PKG_TAB_HEIGHT as f64);
        // Compute current group bboxes from positions.
        let compute_bounds =
            |positions: &BTreeMap<String, (f64, f64)>| -> BTreeMap<String, (f64, f64, f64, f64)> {
                let mut bb: BTreeMap<String, (f64, f64, f64, f64)> = BTreeMap::new();
                let mut by_group: BTreeMap<String, Vec<(f64, f64, f64, f64)>> = BTreeMap::new();
                for n in nodes {
                    if let Some(parent) = &n.parent {
                        if let Some(&(x, y)) = positions.get(n.id.as_str()) {
                            by_group
                                .entry(parent.clone())
                                .or_default()
                                .push((x, y, n.width, n.height));
                        }
                    }
                }
                for (g, members) in by_group {
                    let mut min_x = f64::MAX;
                    let mut min_y = f64::MAX;
                    let mut max_x = f64::MIN;
                    let mut max_y = f64::MIN;
                    for (x, y, w, h) in members {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x + w);
                        max_y = max_y.max(y + h);
                    }
                    if min_x != f64::MAX {
                        bb.insert(
                            g,
                            (
                                min_x - pad,
                                min_y - pad - label_reserve,
                                (max_x - min_x) + pad * 2.0,
                                (max_y - min_y) + pad * 2.0 + label_reserve,
                            ),
                        );
                    }
                }
                bb
            };

        let min_gap = GROUP_COLLISION_MIN_GAP;
        let collision_passes = if options.skip_group_collision_resolution {
            0
        } else {
            GROUP_COLLISION_MAX_PASSES
        };
        // Iterate up to collision_passes; normally GROUP_COLLISION_MAX_PASSES.
        // Usecase diagrams set this to 0 to avoid excessive horizontal spread.
        for _ in 0..collision_passes {
            let bb = compute_bounds(&positions);
            let grouped_span_width = {
                let min_x = bb.values().map(|(x, _, _, _)| *x).fold(f64::MAX, f64::min);
                let max_x = bb
                    .values()
                    .map(|(x, _, w, _)| x + w)
                    .fold(f64::MIN, f64::max);
                if min_x == f64::MAX {
                    0.0
                } else {
                    max_x - min_x
                }
            };
            let prefer_vertical_shift = grouped_span_width > wrap_rank_width;
            // Find first overlapping pair (sorted by group id for determinism).
            let mut overlap: Option<(String, f64, bool)> = None;
            #[allow(clippy::type_complexity)] // simple (id, bbox) pairs; tuple is fine here
            let groups: Vec<(&String, &(f64, f64, f64, f64))> = bb.iter().collect();
            'outer: for (i, (ga, &(ax, ay, aw, ah))) in groups.iter().enumerate() {
                for (gb, &(bx, by, bw, bh)) in &groups[i + 1..] {
                    let a_right = ax + aw;
                    let a_bottom = ay + ah;
                    let b_right = bx + bw;
                    let b_bottom = by + bh;
                    let x_overlap = a_right > bx && b_right > ax;
                    let y_overlap = a_bottom > by && b_bottom > ay;
                    if x_overlap && y_overlap {
                        let staggered_tops = (ay - by).abs() > min_gap / 2.0;
                        let (shift_target, shift_amount, shift_down) = if prefer_vertical_shift
                            || (options.stack_staggered_group_collisions && staggered_tops)
                        {
                            // Wide grouped diagrams are more readable when
                            // colliding frames stack into rows instead of
                            // stretching into one extremely long row.
                            //
                            // Also stack lower-starting package groups
                            // vertically. Otherwise a small downstream
                            // package can sit inside a taller sibling group's
                            // inter-rank channel, collapsing routed
                            // lollipop/interface lanes onto that package's
                            // header-avoidance line.
                            if ay <= by {
                                (gb.to_string(), a_bottom - by + min_gap, true)
                            } else {
                                (ga.to_string(), b_bottom - ay + min_gap, true)
                            }
                        } else if ax <= bx {
                            // Shift the right-side group rightward.
                            (gb.to_string(), a_right - bx + min_gap, false)
                        } else {
                            (ga.to_string(), b_right - ax + min_gap, false)
                        };
                        overlap = Some((shift_target, shift_amount, shift_down));
                        break 'outer;
                    }
                }
            }
            match overlap {
                None => break,
                Some((g, delta, shift_down)) => {
                    // Shift all members of group `g` along the selected axis.
                    for n in nodes {
                        if n.parent.as_deref() == Some(g.as_str()) {
                            if let Some(p) = positions.get_mut(n.id.as_str()) {
                                if shift_down {
                                    p.1 += delta;
                                } else {
                                    p.0 += delta;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Canvas size — recompute to include any post-shift rightward extension.
    // Use canvas_right_margin when set; this decouples the large top/left
    // canvas_margin (which absorbs titles and package-label tabs) from the
    // right-side gutter, preventing inflated canvases on grouped diagrams.
    let canvas_content_width = {
        let max_right = positions
            .iter()
            .map(|(id, &(x, _))| {
                let w = node_by_id
                    .get(id.as_str())
                    .map(|n| n.width)
                    .unwrap_or(COMPONENT_BOX_WIDTH as f64);
                x + w
            })
            .fold(0.0_f64, f64::max);
        let right_margin = options.canvas_right_margin.unwrap_or(options.canvas_margin);
        max_right + right_margin
    };
    let canvas_height = {
        let bottom = visual_rows
            .last()
            .zip(row_y.last())
            .map(|(ids, y)| {
                y + ids
                    .iter()
                    .filter_map(|id| node_by_id.get(id.as_str()))
                    .map(|n| n.height)
                    .fold(0.0_f64, f64::max)
            })
            .unwrap_or(options.canvas_margin);
        bottom + options.canvas_margin
    };

    (positions, canvas_content_width, canvas_height)
}

/// Partition an overly wide single rank into balanced multi-row bands while
/// preserving node order (and keeping consecutive same-group runs intact when
/// each group fits within `max_width`).
fn wrap_rank_balanced(
    ids: &[String],
    node_by_id: &BTreeMap<&str, &NodeSize>,
    node_separation: f64,
    max_width: f64,
) -> Vec<Vec<String>> {
    let measure = |slice: &[String]| -> f64 {
        let total_w: f64 = slice
            .iter()
            .filter_map(|id| node_by_id.get(id.as_str()))
            .map(|n| n.width)
            .sum();
        total_w + (slice.len().saturating_sub(1) as f64) * node_separation
    };

    // Build atomic chunks: keep consecutive members of the same parent group
    // together unless that single group alone already exceeds `max_width`.
    let mut chunks: Vec<Vec<String>> = Vec::new();
    let mut i = 0;
    while i < ids.len() {
        let parent = node_by_id
            .get(ids[i].as_str())
            .and_then(|n| n.parent.as_deref());
        if let Some(group) = parent {
            let start = i;
            while i < ids.len()
                && node_by_id
                    .get(ids[i].as_str())
                    .and_then(|n| n.parent.as_deref())
                    == Some(group)
            {
                i += 1;
            }
            let run = &ids[start..i];
            if measure(run) <= max_width {
                chunks.push(run.to_vec());
            } else {
                for id in run {
                    chunks.push(vec![id.clone()]);
                }
            }
        } else {
            chunks.push(vec![ids[i].clone()]);
            i += 1;
        }
    }

    let m = chunks.len();
    if m < 2 {
        return vec![ids.to_vec()];
    }

    let chunk_widths: Vec<f64> = chunks.iter().map(|c| measure(c)).collect();
    // Prefix sums of chunk widths (plus separators between chunks) for O(1) range width.
    let mut prefix_w = vec![0.0_f64; m + 1];
    for idx in 0..m {
        prefix_w[idx + 1] = prefix_w[idx] + chunk_widths[idx];
    }
    let span_width = |start: usize, end: usize| -> f64 {
        if start >= end {
            return 0.0;
        }
        (prefix_w[end] - prefix_w[start]) + ((end - start - 1) as f64) * node_separation
    };

    // Greedy pass determines the minimum feasible row count under `max_width`.
    let mut greedy_rows: Vec<(usize, usize)> = Vec::new();
    let mut row_start = 0;
    for end in 1..=m {
        if end > row_start + 1 && span_width(row_start, end) > max_width {
            greedy_rows.push((row_start, end - 1));
            row_start = end - 1;
        }
    }
    greedy_rows.push((row_start, m));
    let k = greedy_rows.len();
    if k <= 1 {
        return vec![ids.to_vec()];
    }

    // For moderate ranks, use exact DP to pick `k` contiguous rows that respect
    // `max_width` (whenever a row has >1 chunk) while minimizing width variance
    // around the ideal row width — avoiding lopsided 6+1 orphan rows.
    if m <= 80 {
        let total_span = span_width(0, m);
        let ideal_w = ((total_span - ((k - 1) as f64) * node_separation) / (k as f64)).max(1.0);
        let mut dp = vec![vec![f64::INFINITY; m + 1]; k + 1];
        let mut prev = vec![vec![0usize; m + 1]; k + 1];
        dp[0][0] = 0.0;

        for row in 1..=k {
            for end in row..=m {
                for start in (row - 1)..end {
                    let prior = dp[row - 1][start];
                    if !prior.is_finite() {
                        continue;
                    }
                    let w = span_width(start, end);
                    if end - start > 1 && w > max_width {
                        continue;
                    }
                    let diff = w - ideal_w;
                    let cost = prior + diff * diff;
                    if cost < dp[row][end] {
                        dp[row][end] = cost;
                        prev[row][end] = start;
                    }
                }
            }
        }

        if dp[k][m].is_finite() {
            let mut ranges = Vec::with_capacity(k);
            let mut end = m;
            for row in (1..=k).rev() {
                let start = prev[row][end];
                ranges.push((start, end));
                end = start;
            }
            ranges.reverse();
            return ranges
                .into_iter()
                .map(|(start, end)| {
                    chunks[start..end]
                        .iter()
                        .flat_map(|c| c.iter().cloned())
                        .collect()
                })
                .collect();
        }
    }

    greedy_rows
        .into_iter()
        .map(|(start, end)| {
            chunks[start..end]
                .iter()
                .flat_map(|c| c.iter().cloned())
                .collect()
        })
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────────
