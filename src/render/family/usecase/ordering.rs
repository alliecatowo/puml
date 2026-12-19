use std::collections::{BTreeMap, BTreeSet};

use super::super::group_frames::RenderGroupFrame;
use super::types::ColumnRouteMeta;

// ── Pure algorithmic helpers (deterministic, general) ─────────────────────────

/// Planar in-order traversal of the external actor generalization forest:
/// for any node with ≥2 children, splits children into left and right halves
/// around the parent; for a single child, expands outward away from the
/// grandparent so generalization lines never cross sibling actor bands.
pub(super) fn planar_actor_order(
    decl_order: &[String],
    external_actors: &BTreeSet<String>,
    actor_children: &BTreeMap<String, Vec<String>>,
    actor_parent: &BTreeMap<String, String>,
) -> Vec<String> {
    let decl_rank: BTreeMap<&str, usize> = decl_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();

    fn subtree_size(
        node: &str,
        children: &BTreeMap<String, Vec<String>>,
        visited: &mut BTreeSet<String>,
    ) -> usize {
        if !visited.insert(node.to_string()) {
            return 0;
        }
        let mut sz = 1;
        if let Some(ch) = children.get(node) {
            for c in ch {
                sz += subtree_size(c, children, visited);
            }
        }
        sz
    }

    fn traverse(
        node: &str,
        expand_left: bool,
        children: &BTreeMap<String, Vec<String>>,
        decl_rank: &BTreeMap<&str, usize>,
        visited: &mut BTreeSet<String>,
        out: &mut Vec<String>,
    ) {
        if !visited.insert(node.to_string()) {
            return;
        }
        let mut ch = children.get(node).cloned().unwrap_or_default();
        // Sort smaller subtrees first (so compact leaf subtrees sit on the left
        // side of a root and deeper chains expand smoothly on the right), with
        // declaration order as deterministic tie-breaker.
        ch.sort_by_key(|c| {
            let mut v = BTreeSet::new();
            (
                subtree_size(c, children, &mut v),
                decl_rank.get(c.as_str()).copied().unwrap_or(usize::MAX),
            )
        });
        match ch.len() {
            0 => out.push(node.to_string()),
            1 => {
                if expand_left {
                    traverse(&ch[0], true, children, decl_rank, visited, out);
                    out.push(node.to_string());
                } else {
                    out.push(node.to_string());
                    traverse(&ch[0], false, children, decl_rank, visited, out);
                }
            }
            m => {
                let mid = m / 2;
                for c in &ch[..mid] {
                    traverse(c, true, children, decl_rank, visited, out);
                }
                out.push(node.to_string());
                for c in &ch[mid..] {
                    traverse(c, false, children, decl_rank, visited, out);
                }
            }
        }
    }

    let roots: Vec<String> = decl_order
        .iter()
        .filter(|id| external_actors.contains(*id) && !actor_parent.contains_key(*id))
        .cloned()
        .collect();
    let mut visited = BTreeSet::new();
    let mut out = Vec::new();
    for r in &roots {
        traverse(r, false, actor_children, &decl_rank, &mut visited, &mut out);
    }
    // Safety net for cyclic malformed actor generalizations.
    for id in decl_order {
        if external_actors.contains(id) && !visited.contains(id) {
            traverse(
                id,
                false,
                actor_children,
                &decl_rank,
                &mut visited,
                &mut out,
            );
        }
    }
    out
}

pub(super) fn compute_actor_depths(
    actor_order: &[String],
    actor_parent: &BTreeMap<String, String>,
) -> BTreeMap<String, usize> {
    let mut depths = BTreeMap::new();
    for a in actor_order {
        let mut d = 0usize;
        let mut cur = a.as_str();
        let mut seen = BTreeSet::new();
        while let Some(p) = actor_parent.get(cur) {
            if !seen.insert(cur) {
                break;
            }
            d += 1;
            cur = p.as_str();
        }
        depths.insert(a.clone(), d);
    }
    depths
}

pub(super) fn compute_dag_ranks(
    nodes: &[String],
    edges: &[(String, String, i32)],
) -> BTreeMap<String, usize> {
    let node_set: BTreeSet<&str> = nodes.iter().map(|s| s.as_str()).collect();
    let mut in_deg: BTreeMap<&str, usize> = nodes.iter().map(|s| (s.as_str(), 0)).collect();
    let mut fwd: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (u, v, _) in edges {
        if u != v && node_set.contains(u.as_str()) && node_set.contains(v.as_str()) {
            fwd.entry(u.as_str()).or_default().push(v.as_str());
            *in_deg.entry(v.as_str()).or_insert(0) += 1;
        }
    }
    let mut ranks: BTreeMap<String, usize> = nodes.iter().map(|s| (s.clone(), 0)).collect();
    let mut queue: Vec<&str> = nodes
        .iter()
        .map(|s| s.as_str())
        .filter(|id| in_deg.get(id).copied().unwrap_or(0) == 0)
        .collect();
    let mut visited = 0usize;
    while !queue.is_empty() && visited < nodes.len() * 2 {
        let u = queue.remove(0);
        visited += 1;
        let ru = ranks.get(u).copied().unwrap_or(0);
        if let Some(succs) = fwd.get(u) {
            for &v in succs {
                let entry = ranks.entry(v.to_string()).or_insert(0);
                if ru + 1 > *entry {
                    *entry = ru + 1;
                }
                let deg = in_deg.entry(v).or_insert(0);
                *deg = deg.saturating_sub(1);
                if *deg == 0 {
                    queue.push(v);
                }
            }
        }
    }
    ranks
}

/// Order sibling boundaries left-to-right by topological sort of cross-boundary
/// edges, breaking ties by original declaration order.
pub(super) fn order_sibling_boundaries<'a>(
    top_frames: &[&'a RenderGroupFrame],
    node_outer_group: &BTreeMap<String, String>,
    non_actor_edges: &[(String, String, i32)],
) -> Vec<&'a RenderGroupFrame> {
    let n = top_frames.len();
    if n <= 1 {
        return top_frames.to_vec();
    }
    let scope_idx: BTreeMap<&str, usize> = top_frames
        .iter()
        .enumerate()
        .map(|(i, f)| (f.scope.as_str(), i))
        .collect();
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    let mut in_deg = vec![0usize; n];
    for (u, v, _) in non_actor_edges {
        if let (Some(&iu), Some(&iv)) = (
            node_outer_group
                .get(u)
                .and_then(|s| scope_idx.get(s.as_str())),
            node_outer_group
                .get(v)
                .and_then(|s| scope_idx.get(s.as_str())),
        ) {
            if iu != iv && adj[iu].insert(iv) {
                in_deg[iv] += 1;
            }
        }
    }
    let mut ready: BTreeSet<usize> = (0..n).filter(|&i| in_deg[i] == 0).collect();
    let mut result = Vec::with_capacity(n);
    let mut placed = vec![false; n];
    while let Some(i) = ready.pop_first() {
        placed[i] = true;
        result.push(top_frames[i]);
        for &j in &adj[i] {
            in_deg[j] = in_deg[j].saturating_sub(1);
            if in_deg[j] == 0 && !placed[j] {
                ready.insert(j);
            }
        }
    }
    // Append any frames involved in a cycle in declaration order.
    for (i, f) in top_frames.iter().enumerate() {
        if !placed[i] {
            result.push(*f);
        }
    }
    result
}

/// Order nodes inside a single actor band vertically:
/// standalone actor-connected leaves come first (so row 0 is a clean straight
/// top-entry target), followed by internal dependency chains ordered top-down
/// by local DAG rank (so `<<extend>>` / `<<include>>` chains stay contiguous!).
pub(super) fn order_band_stack_nodes(
    nodes: &[String],
    non_actor_edges: &[(String, String, i32)],
    target_actors: &BTreeMap<String, Vec<String>>,
    band_actor: Option<&String>,
) -> Vec<String> {
    if nodes.len() <= 1 {
        return nodes.to_vec();
    }
    let nset: BTreeSet<&str> = nodes.iter().map(|s| s.as_str()).collect();
    let mut has_internal_edge: BTreeSet<&str> = BTreeSet::new();
    for (u, v, _) in non_actor_edges {
        if u != v && nset.contains(u.as_str()) && nset.contains(v.as_str()) {
            has_internal_edge.insert(u.as_str());
            has_internal_edge.insert(v.as_str());
        }
    }
    let ranks = compute_dag_ranks(nodes, non_actor_edges);
    let mut standalone: Vec<String> = Vec::new();
    let mut chained: Vec<String> = Vec::new();
    for id in nodes {
        if has_internal_edge.contains(id.as_str()) {
            chained.push(id.clone());
        } else {
            standalone.push(id.clone());
        }
    }
    // Sort chained nodes by local DAG rank (preserving declaration order on ties).
    let decl_pos: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();
    chained.sort_by_key(|id| {
        (
            ranks.get(id).copied().unwrap_or(0),
            decl_pos.get(id.as_str()).copied().unwrap_or(0),
        )
    });
    // Put actor-directly-connected standalone leaves first so Row 0 is a direct
    // top-entry target for the band's actor whenever one exists.
    let direct_standalone: Vec<String> = standalone
        .iter()
        .filter(|id| {
            band_actor.is_some_and(|a| {
                target_actors
                    .get(*id)
                    .is_some_and(|list| list.iter().any(|x| x == a))
            })
        })
        .cloned()
        .collect();
    let other_standalone: Vec<String> = standalone
        .into_iter()
        .filter(|id| !direct_standalone.contains(id))
        .collect();
    let mut out = Vec::with_capacity(nodes.len());
    out.extend(direct_standalone);
    out.extend(chained);
    out.extend(other_standalone);
    out
}

/// Order nodes inside a multi-boundary column vertically, respecting internal
/// DAG dependencies and keeping chains contiguous. For middle columns that have
/// BOTH leftward and rightward cross-boundary edges, places leftward-connected
/// chains in upper rows and rightward-exiting nodes in lower rows so the right
/// comb corridor never crosses outgoing right edges!
pub(super) fn order_boundary_column_nodes(
    nodes: &[String],
    non_actor_edges: &[(String, String, i32)],
    node_cross_left: &BTreeSet<String>,
    node_cross_right: &BTreeSet<String>,
    is_middle_bridge: bool,
) -> Vec<String> {
    if nodes.len() <= 1 {
        return nodes.to_vec();
    }
    let nset: BTreeSet<&str> = nodes.iter().map(|s| s.as_str()).collect();
    let decl_pos: BTreeMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, s)| (s.as_str(), i))
        .collect();

    // Find undirected connected components of intra-boundary edges.
    let mut undir: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (u, v, _) in non_actor_edges {
        if u != v && nset.contains(u.as_str()) && nset.contains(v.as_str()) {
            undir.entry(u.as_str()).or_default().push(v.as_str());
            undir.entry(v.as_str()).or_default().push(u.as_str());
        }
    }
    let mut visited: BTreeSet<&str> = BTreeSet::new();
    let mut components: Vec<Vec<String>> = Vec::new();
    for id in nodes {
        if !visited.insert(id.as_str()) {
            continue;
        }
        let mut comp = vec![id.clone()];
        let mut stack = vec![id.as_str()];
        while let Some(cur) = stack.pop() {
            if let Some(nbs) = undir.get(cur) {
                for &nb in nbs {
                    if visited.insert(nb) {
                        comp.push(nb.to_string());
                        stack.push(nb);
                    }
                }
            }
        }
        // Order each component by local DAG rank, then declaration order.
        let ranks = compute_dag_ranks(&comp, non_actor_edges);
        comp.sort_by_key(|s| {
            (
                ranks.get(s).copied().unwrap_or(0),
                decl_pos.get(s.as_str()).copied().unwrap_or(0),
            )
        });
        components.push(comp);
    }

    if is_middle_bridge {
        // Left-connected components first (priority 0), neutral (1), right-exiting last (2).
        components.sort_by_key(|comp| {
            let has_l = comp.iter().any(|s| node_cross_left.contains(s));
            let has_r = comp.iter().any(|s| node_cross_right.contains(s));
            let prio = if has_l && !has_r {
                0
            } else if has_r && !has_l {
                2
            } else {
                1
            };
            let first_decl = comp
                .iter()
                .filter_map(|s| decl_pos.get(s.as_str()).copied())
                .min()
                .unwrap_or(0);
            (prio, first_decl)
        });
    }

    components.into_iter().flatten().collect()
}

/// Align the y-coordinates of cross-boundary nodes that already sit on the same
/// row index (e.g. Row 2 in Col 1 and Row 2 in Col 2) when row heights differed
/// slightly due to an intra-column labeled edge gap above one of them.
pub(super) fn align_cross_boundary_row_ys(
    col_nodes_list: &[Vec<String>],
    col_is_nested: &[bool],
    non_actor_edges: &[(String, String, i32)],
    node_outer_group: &BTreeMap<String, String>,
    scope_to_col: &BTreeMap<&str, usize>,
    dim_map: &BTreeMap<String, (i32, i32)>,
    positions: &mut BTreeMap<String, (i32, i32)>,
) {
    let mut row_of: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for (c, nodes) in col_nodes_list.iter().enumerate() {
        for (r, id) in nodes.iter().enumerate() {
            row_of.insert(id.as_str(), (c, r));
        }
    }
    for (u, v, _) in non_actor_edges {
        let cu = node_outer_group
            .get(u)
            .and_then(|s| scope_to_col.get(s.as_str()).copied());
        let cv = node_outer_group
            .get(v)
            .and_then(|s| scope_to_col.get(s.as_str()).copied());
        let (Some(c1), Some(c2)) = (cu, cv) else {
            continue;
        };
        if c1.abs_diff(c2) != 1 {
            continue;
        }
        if col_is_nested.get(c1).copied().unwrap_or(false)
            || col_is_nested.get(c2).copied().unwrap_or(false)
        {
            continue;
        }
        let (Some(&(_, r1)), Some(&(_, r2))) = (row_of.get(u.as_str()), row_of.get(v.as_str()))
        else {
            continue;
        };
        if r1 != r2 {
            continue;
        }
        let (Some(&(_, y1)), Some(&(_, y2))) = (positions.get(u), positions.get(v)) else {
            continue;
        };
        let target_y = y1.max(y2);
        let shift_col_from =
            |col: usize, start_r: usize, delta: i32, pos: &mut BTreeMap<String, (i32, i32)>| {
                if delta <= 0 {
                    return;
                }
                for id in col_nodes_list[col].iter().skip(start_r) {
                    if let Some(p) = pos.get_mut(id) {
                        p.1 += delta;
                    }
                }
            };
        if y1 < target_y {
            shift_col_from(c1, r1, target_y - y1, positions);
        } else if y2 < target_y {
            shift_col_from(c2, r2, target_y - y2, positions);
        }
        let _ = dim_map;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn place_external_actors_by_barycenter(
    actor_order: &[String],
    actor_depths: &BTreeMap<String, usize>,
    actor_targets: &BTreeMap<String, Vec<String>>,
    dim_map: &BTreeMap<String, (i32, i32)>,
    positions: &mut BTreeMap<String, (i32, i32)>,
    margin_x: i32,
    content_top_y: i32,
    actor_row_step: i32,
    fallback_cx: i32,
) {
    if actor_order.is_empty() {
        return;
    }
    let mut by_depth: BTreeMap<usize, Vec<(String, i32)>> = BTreeMap::new();
    for (idx, a) in actor_order.iter().enumerate() {
        let depth = actor_depths.get(a).copied().unwrap_or(0);
        let desired_cx = actor_targets
            .get(a)
            .and_then(|targets| {
                let xs: Vec<i32> = targets
                    .iter()
                    .filter_map(|t| {
                        let &(tx, _) = positions.get(t)?;
                        let tw = dim_map.get(t).map_or(120, |d| d.0);
                        Some(tx + tw / 2)
                    })
                    .collect();
                if xs.is_empty() {
                    None
                } else {
                    Some(xs.iter().sum::<i32>() / xs.len() as i32)
                }
            })
            .unwrap_or(fallback_cx + (idx as i32 - actor_order.len() as i32 / 2) * 140);
        by_depth
            .entry(depth)
            .or_default()
            .push((a.clone(), desired_cx));
    }

    let min_actor_gap = 36;
    for (depth, mut row) in by_depth {
        let ay = content_top_y + depth as i32 * actor_row_step;
        row.sort_by_key(|(_, cx)| *cx);

        // Spread actors cleanly so neither actor boxes nor their fan manifolds overlap.
        let mut placed_x: Vec<(String, i32, i32)> = Vec::with_capacity(row.len());
        for (a, desired_cx) in row {
            let aw = dim_map.get(&a).map_or(100, |d| d.0);
            let fan_n = actor_targets.get(&a).map_or(0, |v| v.len());
            let fan_w = if fan_n <= 1 {
                aw
            } else {
                let fg = if fan_n <= 3 {
                    40
                } else if fan_n == 4 {
                    32
                } else {
                    24
                };
                aw.max((fan_n as i32 - 1) * fg + 16)
            };
            let mut left = (desired_cx - fan_w / 2).max(margin_x);
            if let Some(&(_, prev_left, prev_w)) = placed_x.last() {
                let min_left = prev_left + prev_w + min_actor_gap;
                if left < min_left {
                    left = min_left;
                }
            }
            placed_x.push((a, left, fan_w));
        }
        // Center single-row actors when there's extra room on the left? No — keeping
        // each actor aligned directly over its own boundary column is cleanest!
        for (a, slot_left, slot_w) in placed_x {
            let aw = dim_map.get(&a).map_or(100, |d| d.0);
            let cx = slot_left + slot_w / 2;
            positions.insert(a, (cx - aw / 2, ay));
        }
    }
}

pub(super) fn count_comb_targets_in_col(
    col: &ColumnRouteMeta,
    actor_targets: &BTreeMap<String, Vec<String>>,
) -> usize {
    let set: BTreeSet<&str> = col.node_order.iter().map(|s| s.as_str()).collect();
    actor_targets
        .values()
        .flat_map(|targets| targets.iter())
        .filter(|t| set.contains(t.as_str()))
        .count()
}
