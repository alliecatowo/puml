use super::{LayoutOptions, NodeSize};
use crate::render::layout_constants::{
    COMPONENT_BOX_HEIGHT, COMPONENT_BOX_WIDTH, GROUP_COLLISION_MAX_PASSES, GROUP_COLLISION_MIN_GAP,
};
use std::cmp::Reverse;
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
    let wrap_rank_width = 2200.0;
    let min_wrapped_rank_nodes = 8;
    let mut visual_rows: Vec<Vec<String>> = Vec::new();
    for r in 0..=max_rank {
        let Some(ids) = rank_order.get(&r) else {
            continue;
        };
        if has_groups && ids.len() >= min_wrapped_rank_nodes && rank_width(ids) > wrap_rank_width {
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
        let row_bottom = visual_rows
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
        let base_height = row_bottom + options.canvas_margin;
        let pos_bottom = positions
            .iter()
            .map(|(id, &(_, y))| {
                let h = node_by_id
                    .get(id.as_str())
                    .map(|n| n.height)
                    .unwrap_or(COMPONENT_BOX_HEIGHT as f64);
                y + h
            })
            .fold(0.0_f64, f64::max);
        // When `canvas_right_margin` is set, `canvas_margin` absorbs large
        // top-only title/tab overhead while the caller adds its own outer
        // bottom margin; use `group_padding` so downward collision shifts
        // accurately grow `canvas_height` without adding duplicate top-header
        // whitespace at the bottom.
        let post_shift_margin = if options.canvas_right_margin.is_some() {
            options.group_padding
        } else {
            options.canvas_margin
        };
        base_height.max(pos_bottom + post_shift_margin)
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

// ─────────────────────────────────────────────────────────────────────────────
