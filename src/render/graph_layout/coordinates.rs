mod wrapping;
use super::channel_gap::estimate_channel_track_counts;
use super::{EdgeSpec, LayoutOptions, NodeSize};
use crate::render::layout_constants::{
    COMPONENT_BOX_WIDTH, GROUP_COLLISION_MAX_PASSES, GROUP_COLLISION_MIN_GAP, PKG_TAB_HEIGHT,
};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use wrapping::wrap_rank_balanced;

pub(super) fn assign_coordinates(
    nodes: &[NodeSize],
    edges: &[EdgeSpec],
    ranks: &BTreeMap<String, usize>,
    reversed_edges: &BTreeSet<String>,
    rank_order: &BTreeMap<usize, Vec<String>>,
    options: &LayoutOptions,
) -> (BTreeMap<String, (f64, f64)>, f64, f64) {
    let node_by_id: BTreeMap<&str, &NodeSize> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();

    let max_rank = ranks.values().copied().max().unwrap_or(0);

    let pair_gap = |left_id: &str, right_id: &str| -> f64 {
        if !options.cluster_groups_within_rank {
            return options.node_separation;
        }
        let lp = node_by_id.get(left_id).and_then(|n| n.parent.as_deref());
        let rp = node_by_id.get(right_id).and_then(|n| n.parent.as_deref());
        match (lp, rp) {
            (Some(a), Some(b)) if a != b => options
                .node_separation
                .max(2.0 * options.group_padding + 24.0),
            (Some(_), None) | (None, Some(_)) => {
                options.node_separation.max(options.group_padding + 16.0)
            }
            _ => options.node_separation,
        }
    };

    let rank_width = |ids: &[String]| -> f64 {
        let total_node_w: f64 = ids
            .iter()
            .filter_map(|id| node_by_id.get(id.as_str()))
            .map(|n| n.width)
            .sum();
        let total_gaps: f64 = ids
            .windows(2)
            .map(|w| pair_gap(w[0].as_str(), w[1].as_str()))
            .sum();
        total_node_w + total_gaps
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

    let row_widths: Vec<f64> = visual_rows.iter().map(|ids| rank_width(ids)).collect();
    let max_rank_width = row_widths.iter().cloned().fold(0.0_f64, f64::max);
    // Note: canvas_content_width is recomputed at the bottom after the
    // post-layout group-collision shift, which may extend the canvas right.

    // Compute per-node horizontal placement (row index, left x, center x) first
    // so separated-track channel gaps can reserve exact vertical headroom for
    // multi-track channels before row y positions are fixed.
    let mut node_horiz: BTreeMap<&str, (usize, f64, f64)> = BTreeMap::new();
    for (row_idx, ids) in visual_rows.iter().enumerate() {
        let rw = row_widths[row_idx];
        let rank_start_x = options.canvas_margin + (max_rank_width - rw) / 2.0;
        let mut x = rank_start_x;
        for (idx, id) in ids.iter().enumerate() {
            let w = node_by_id
                .get(id.as_str())
                .map(|n| n.width)
                .unwrap_or(COMPONENT_BOX_WIDTH as f64);
            node_horiz.insert(id.as_str(), (row_idx, x, x + w / 2.0));
            let gap = ids
                .get(idx + 1)
                .map(|next| pair_gap(id.as_str(), next.as_str()))
                .unwrap_or(options.node_separation);
            x += w + gap;
        }
    }

    let channel_track_counts = if options.separate_channel_tracks && visual_rows.len() >= 2 {
        estimate_channel_track_counts(
            visual_rows.len(),
            edges,
            reversed_edges,
            &node_by_id,
            &node_horiz,
            &options.shared_source_port_edges,
        )
    } else {
        Vec::new()
    };

    let label_reserve_for_gap = options.group_label_reserve.unwrap_or(PKG_TAB_HEIGHT as f64);
    let already_stacked_by_groups = |row_idx: usize, reserved: f64| -> bool {
        if !options.stack_staggered_group_collisions
            || options.skip_group_collision_resolution
            || row_idx + 1 >= visual_rows.len()
        {
            return false;
        }
        let stacked_gap =
            2.0 * options.group_padding + label_reserve_for_gap + GROUP_COLLISION_MIN_GAP;
        if stacked_gap < reserved {
            return false;
        }
        let row_groups = |ids: &[String]| -> Option<BTreeMap<&str, (f64, f64)>> {
            let mut spans: BTreeMap<&str, (f64, f64)> = BTreeMap::new();
            for id in ids {
                let n = node_by_id.get(id.as_str())?;
                let parent = n.parent.as_deref()?;
                let &(_, nx, _) = node_horiz.get(id.as_str())?;
                let l = nx - options.group_padding;
                let r = nx + n.width + options.group_padding;
                spans
                    .entry(parent)
                    .and_modify(|e| {
                        e.0 = e.0.min(l);
                        e.1 = e.1.max(r);
                    })
                    .or_insert((l, r));
            }
            (!spans.is_empty()).then_some(spans)
        };
        let (Some(upper), Some(lower)) = (
            row_groups(&visual_rows[row_idx]),
            row_groups(&visual_rows[row_idx + 1]),
        ) else {
            return false;
        };
        if upper.keys().any(|g| lower.contains_key(g)) {
            return false;
        }
        lower
            .values()
            .all(|&(ll, lr)| upper.values().any(|&(ul, ur)| ur > ll && lr > ul))
    };

    // Compute per-visual-row y positions. Very wide grouped ranks are split
    // into wrapped rows, giving the router real vertical channels instead of
    // one pathological all-in-one-row canvas. Under `separate_channel_tracks`,
    // reserve marker + track + arrowhead headroom for channels carrying >= 2
    // distinct horizontal tracks while leaving single-track channels untouched.
    let mut row_y: Vec<f64> = Vec::with_capacity(visual_rows.len());
    {
        let mut y = options.canvas_margin;
        for (row_idx, ids) in visual_rows.iter().enumerate() {
            row_y.push(y);
            let max_h = ids
                .iter()
                .filter_map(|id| node_by_id.get(id.as_str()))
                .map(|n| n.height)
                .fold(0.0_f64, f64::max);
            let k = channel_track_counts.get(row_idx).copied().unwrap_or(0);
            let channel_gap = if options.separate_channel_tracks && k >= 2 {
                let reserved = 18.0 + ((k - 1) as f64) * 10.0 + 16.0;
                if already_stacked_by_groups(row_idx, reserved) {
                    options.rank_separation
                } else {
                    options.rank_separation.max(reserved)
                }
            } else {
                options.rank_separation
            };
            y += max_h + channel_gap;
        }
    }

    let mut positions: BTreeMap<String, (f64, f64)> = BTreeMap::new();
    for (row_idx, ids) in visual_rows.iter().enumerate() {
        let ry = row_y[row_idx];
        for id in ids {
            if let Some(&(_, x, _)) = node_horiz.get(id.as_str()) {
                positions.insert(id.clone(), (x, ry));
            }
        }
    }

    // ── Post-layout: resolve group-bounds collisions ──────────────────────────
    // When a group has members spanning multiple ranks (e.g. Shared Services
    // with LangSvc at rank N and RenderSupport at rank N+1), its bbox can
    // extend into another group's column at the overlapping rank.  Detect
    // such overlaps using ancestor-rolled-up group bounds and shift the
    // colliding group's entire scope subtree to clear the collision.
    {
        let has_nested_groups = nodes
            .iter()
            .any(|n| n.parent.as_deref().is_some_and(|p| p.contains("::")));
        let min_gap = GROUP_COLLISION_MIN_GAP;
        // Iterate up to max_passes; normally GROUP_COLLISION_MAX_PASSES, or
        // expanded for multi-level nested trees so inner and outer levels all
        // converge cleanly.  Usecase diagrams skip this pass to avoid
        // excessive horizontal spread.
        if !options.skip_group_collision_resolution {
            enum SiblingTarget {
                Group(String),
                LeafNode(String),
            }
            let direct_leaf_count = if has_nested_groups { nodes.len() } else { 0 };
            let mut pass = 0usize;
            loop {
                let bb = super::groups::compute_group_bounds(nodes, &positions, options);
                let max_passes = if has_nested_groups {
                    GROUP_COLLISION_MAX_PASSES.max((bb.len() + direct_leaf_count) * 2)
                } else {
                    GROUP_COLLISION_MAX_PASSES
                };
                if pass >= max_passes {
                    break;
                }
                pass += 1;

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

                // Partition group bboxes by immediate parent scope and resolve
                // sibling collisions deepest-first (depth DESC, then
                // lexicographical), resolving top-level (`""`) siblings last so
                // inner containers settle before outer ancestor bboxes are
                // compared.  Flat diagrams put every group in `""`, preserving
                // exact original pair ordering.
                type SiblingEntry = (SiblingTarget, (f64, f64, f64, f64));
                let mut by_parent: BTreeMap<&str, Vec<SiblingEntry>> = BTreeMap::new();
                for (g, &rect) in &bb {
                    by_parent
                        .entry(scope_parent(g.as_str()))
                        .or_default()
                        .push((SiblingTarget::Group(g.clone()), rect));
                }
                // For nested-group diagrams, also treat direct-child leaf nodes
                // inside any parent scope that contains child subgroups as
                // 1-node sibling entities so a direct child (e.g. an Ingress
                // Controller inside a Cluster) never sits inside a sibling
                // subgroup's frame.
                if has_nested_groups {
                    let parent_scopes: Vec<&str> = by_parent.keys().copied().collect();
                    for parent_scope in parent_scopes {
                        let expected_parent = (!parent_scope.is_empty()).then_some(parent_scope);
                        if let Some(bucket) = by_parent.get_mut(parent_scope) {
                            for n in nodes {
                                if n.parent.as_deref() == expected_parent {
                                    if let Some(&(nx, ny)) = positions.get(n.id.as_str()) {
                                        bucket.push((
                                            SiblingTarget::LeafNode(n.id.clone()),
                                            (nx, ny, n.width, n.height),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                let mut parent_keys: Vec<&str> = by_parent.keys().copied().collect();
                parent_keys.sort_by(|a, b| {
                    Reverse(scope_depth(a))
                        .cmp(&Reverse(scope_depth(b)))
                        .then_with(|| a.cmp(b))
                });

                // Find first overlapping sibling pair (deterministic order).
                let mut overlap: Option<(SiblingTarget, f64, bool)> = None;
                'outer: for parent_key in parent_keys {
                    let Some(siblings) = by_parent.get(parent_key) else {
                        continue;
                    };
                    for (i, (ta, rect_a)) in siblings.iter().enumerate() {
                        let (ax, ay, aw, ah) = *rect_a;
                        for (tb, rect_b) in &siblings[i + 1..] {
                            let (bx, by, bw, bh) = *rect_b;
                            if matches!(ta, SiblingTarget::LeafNode(_))
                                && matches!(tb, SiblingTarget::LeafNode(_))
                            {
                                continue;
                            }
                            let a_right = ax + aw;
                            let a_bottom = ay + ah;
                            let b_right = bx + bw;
                            let b_bottom = by + bh;
                            let x_overlap = a_right > bx && b_right > ax;
                            let y_overlap = a_bottom > by && b_bottom > ay;
                            if x_overlap && y_overlap {
                                let staggered_tops = (ay - by).abs() > min_gap / 2.0;
                                let clone_target = |t: &SiblingTarget| match t {
                                    SiblingTarget::Group(g) => SiblingTarget::Group(g.clone()),
                                    SiblingTarget::LeafNode(id) => {
                                        SiblingTarget::LeafNode(id.clone())
                                    }
                                };
                                let a_left_of_b = if has_nested_groups {
                                    (ax + aw / 2.0) <= (bx + bw / 2.0)
                                } else {
                                    ax <= bx
                                };
                                let (h_target, dx) = if a_left_of_b {
                                    (clone_target(tb), a_right - bx + min_gap)
                                } else {
                                    (clone_target(ta), b_right - ax + min_gap)
                                };
                                let (v_target, dy) = if ay <= by {
                                    (clone_target(tb), a_bottom - by + min_gap)
                                } else {
                                    (clone_target(ta), b_bottom - ay + min_gap)
                                };
                                // Wide grouped diagrams stack colliding frames into
                                // rows instead of stretching horizontally.  For
                                // nested staggered collisions, pick the minimum-
                                // displacement axis (stack downward when dy < dx)
                                // so multi-tier nested layouts stay compact and
                                // avoid pulling downstream tiers far sideways.
                                let use_vertical = if has_nested_groups {
                                    prefer_vertical_shift
                                        || (staggered_tops
                                            && (options.stack_staggered_group_collisions
                                                || dy < dx))
                                } else {
                                    prefer_vertical_shift
                                        || (options.stack_staggered_group_collisions
                                            && staggered_tops)
                                };
                                let (shift_target, shift_amount, shift_down) = if use_vertical {
                                    (v_target, dy, true)
                                } else {
                                    (h_target, dx, false)
                                };
                                overlap = Some((shift_target, shift_amount, shift_down));
                                break 'outer;
                            }
                        }
                    }
                }
                match overlap {
                    None => break,
                    Some((target, delta, shift_down)) => match target {
                        SiblingTarget::Group(g) => {
                            // Shift all members of group `g` (and any nested descendant
                            // sub-scopes) along the selected axis.
                            for n in nodes {
                                if belongs_to_scope(n.parent.as_deref(), g.as_str()) {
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
                        SiblingTarget::LeafNode(id) => {
                            if let Some(p) = positions.get_mut(id.as_str()) {
                                if shift_down {
                                    p.1 += delta;
                                } else {
                                    p.0 += delta;
                                }
                            }
                        }
                    },
                }
            }
        }
    }

    // Canvas size — recompute to include any post-shift rightward/downward extension.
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

fn scope_parent(scope: &str) -> &str {
    scope.rsplit_once("::").map(|(p, _)| p).unwrap_or("")
}

fn scope_depth(scope: &str) -> usize {
    if scope.is_empty() {
        0
    } else {
        scope.split("::").filter(|p| !p.is_empty()).count()
    }
}

fn belongs_to_scope(parent: Option<&str>, scope: &str) -> bool {
    parent.is_some_and(|p| {
        p == scope
            || p.strip_prefix(scope)
                .is_some_and(|rest| rest.starts_with("::"))
    })
}
