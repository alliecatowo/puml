use super::{EdgeSpec, NodeSize};
use std::collections::BTreeMap;

/// Returns: rank → ordered list of node IDs (minimised crossings).
pub(super) fn minimise_crossings(
    nodes: &[NodeSize],
    edges: &[EdgeSpec],
    ranks: &BTreeMap<String, usize>,
    max_iters: usize,
    cluster_groups_within_rank: bool,
) -> BTreeMap<usize, Vec<String>> {
    // Group nodes by rank, initial order = declaration order (stable)
    let mut rank_order: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for n in nodes {
        let r = ranks.get(&n.id).copied().unwrap_or(0);
        rank_order.entry(r).or_default().push(n.id.clone());
    }

    // Build neighbour maps for barycenter calculation
    let mut above_neighbors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut below_neighbors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for e in edges {
        below_neighbors
            .entry(e.from.as_str())
            .or_default()
            .push(e.to.as_str());
        above_neighbors
            .entry(e.to.as_str())
            .or_default()
            .push(e.from.as_str());
    }

    let max_rank = ranks.values().copied().max().unwrap_or(0);

    for _iter in 0..max_iters {
        let changed_before = rank_order.clone();

        // Downward sweep: sort each rank by barycenter of rank-above neighbors
        for r in 1..=max_rank {
            // Clone the above-rank ordering so we can mutably borrow the current rank.
            let pos_above: BTreeMap<String, f64> = rank_order
                .get(&(r - 1))
                .map(|above| {
                    above
                        .iter()
                        .enumerate()
                        .map(|(i, id)| (id.clone(), i as f64))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(cur) = rank_order.get_mut(&r) {
                cur.sort_by(|a, b| {
                    let ba = barycenter_owned(a.as_str(), &above_neighbors, &pos_above);
                    let bb = barycenter_owned(b.as_str(), &above_neighbors, &pos_above);
                    ba.partial_cmp(&bb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.cmp(b))
                });
            }
        }

        // Upward sweep: sort each rank by barycenter of rank-below neighbors
        for r in (0..max_rank).rev() {
            let pos_below: BTreeMap<String, f64> = rank_order
                .get(&(r + 1))
                .map(|below| {
                    below
                        .iter()
                        .enumerate()
                        .map(|(i, id)| (id.clone(), i as f64))
                        .collect()
                })
                .unwrap_or_default();
            if let Some(cur) = rank_order.get_mut(&r) {
                cur.sort_by(|a, b| {
                    let ba = barycenter_owned(a.as_str(), &below_neighbors, &pos_below);
                    let bb = barycenter_owned(b.as_str(), &below_neighbors, &pos_below);
                    ba.partial_cmp(&bb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.cmp(b))
                });
            }
        }

        if rank_order == changed_before {
            break; // stable
        }
    }

    // ── Adjacent-transposition pass (bipartite crossing refinement) ───────────
    // After barycenter sweeps, nodes that share identical barycenters (e.g. two
    // web servers both connected to the same pair of backends — a K_{2,2}
    // bipartite subgraph) converge to a stable but crossing-containing order
    // because all barycenters tie.  A pass of adjacent transpositions resolves
    // this: for every pair of adjacent nodes in a rank, try swapping them and
    // keep the swap only when it strictly reduces the number of edge crossings
    // with the neighbouring ranks.  Repeat until stable (typically 1–3 passes).
    let max_rank = rank_order.keys().copied().max().unwrap_or(0);
    let mut improved = true;
    while improved {
        improved = false;
        for r in 0..=max_rank {
            let order_len = rank_order.get(&r).map(|v| v.len()).unwrap_or(0);
            for i in 0..order_len.saturating_sub(1) {
                let before = crossings_for_rank(&rank_order, &below_neighbors, r);
                if let Some(cur) = rank_order.get_mut(&r) {
                    cur.swap(i, i + 1);
                }
                let after = crossings_for_rank(&rank_order, &below_neighbors, r);
                if after < before {
                    improved = true;
                } else {
                    // Revert — same or worse.
                    if let Some(cur) = rank_order.get_mut(&r) {
                        cur.swap(i, i + 1);
                    }
                }
            }
        }
    }

    if cluster_groups_within_rank {
        let parent_by_id: BTreeMap<&str, Option<&str>> = nodes
            .iter()
            .map(|n| (n.id.as_str(), n.parent.as_deref()))
            .collect();
        for cur in rank_order.values_mut() {
            cluster_rank_by_parent_tree(cur, &parent_by_id);
        }
        // Constrained adjacent-transposition refinement: allow swaps ONLY
        // between adjacent nodes sharing the exact same parent group so
        // internal group ordering stays crossing-minimal without ever
        // interleaving distinct packages.
        let mut improved_grouped = true;
        while improved_grouped {
            improved_grouped = false;
            for r in 0..=max_rank {
                let order_len = rank_order.get(&r).map(|v| v.len()).unwrap_or(0);
                for i in 0..order_len.saturating_sub(1) {
                    let same_parent = rank_order.get(&r).is_some_and(|cur| {
                        parent_by_id.get(cur[i].as_str()) == parent_by_id.get(cur[i + 1].as_str())
                    });
                    if !same_parent {
                        continue;
                    }
                    let before = crossings_for_rank(&rank_order, &below_neighbors, r);
                    if let Some(cur) = rank_order.get_mut(&r) {
                        cur.swap(i, i + 1);
                    }
                    let after = crossings_for_rank(&rank_order, &below_neighbors, r);
                    if after < before {
                        improved_grouped = true;
                    } else if let Some(cur) = rank_order.get_mut(&r) {
                        cur.swap(i, i + 1);
                    }
                }
            }
        }
    }

    rank_order
}

/// Reorder a single rank so nodes sharing any ancestor or direct `parent`
/// group (`::`-delimited scope path) appear contiguously, while ordering
/// groups and their internal members by their crossing-minimized mean rank
/// position. Ungrouped nodes (`parent == None`) stay as singleton leaves at
/// their relative rank position.
fn cluster_rank_by_parent_tree(cur: &mut Vec<String>, parent_by_id: &BTreeMap<&str, Option<&str>>) {
    if cur.len() <= 2 {
        return;
    }
    let grouped_count = cur
        .iter()
        .filter(|id| parent_by_id.get(id.as_str()).and_then(|p| *p).is_some())
        .count();
    if grouped_count < 2 {
        return;
    }

    enum ClusterNode {
        Leaf {
            id: String,
            pos: usize,
        },
        Group {
            key: String,
            children: BTreeMap<String, ClusterNode>,
            leaves: Vec<(usize, String)>,
        },
    }

    impl ClusterNode {
        fn insert(&mut self, scope: &[&str], id: String, pos: usize) {
            let ClusterNode::Group {
                children, leaves, ..
            } = self
            else {
                return;
            };
            if let Some((&head, tail)) = scope.split_first() {
                let entry =
                    children
                        .entry(head.to_string())
                        .or_insert_with(|| ClusterNode::Group {
                            key: head.to_string(),
                            children: BTreeMap::new(),
                            leaves: Vec::new(),
                        });
                entry.insert(tail, id, pos);
            } else {
                leaves.push((pos, id));
            }
        }

        fn stats(&self) -> (usize, usize, usize, &str) {
            match self {
                Self::Leaf { id, pos } => (*pos, 1, *pos, id.as_str()),
                Self::Group {
                    key,
                    children,
                    leaves,
                } => {
                    let mut sum = 0usize;
                    let mut count = 0usize;
                    let mut min_pos = usize::MAX;
                    for &(p, _) in leaves {
                        sum += p;
                        count += 1;
                        min_pos = min_pos.min(p);
                    }
                    for child in children.values() {
                        let (cs, cc, cm, _) = child.stats();
                        sum += cs;
                        count += cc;
                        min_pos = min_pos.min(cm);
                    }
                    (sum, count.max(1), min_pos, key.as_str())
                }
            }
        }

        fn flatten(self, out: &mut Vec<String>) {
            match self {
                Self::Leaf { id, .. } => out.push(id),
                Self::Group {
                    children, leaves, ..
                } => {
                    let mut items: Vec<ClusterNode> = children.into_values().collect();
                    for (pos, id) in leaves {
                        items.push(ClusterNode::Leaf { id, pos });
                    }
                    items.sort_by(|a, b| {
                        let (sa, ca, ma, ka) = a.stats();
                        let (sb, cb, mb, kb) = b.stats();
                        let mean_a = (sa as f64) / (ca as f64);
                        let mean_b = (sb as f64) / (cb as f64);
                        mean_a
                            .partial_cmp(&mean_b)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| ma.cmp(&mb))
                            .then_with(|| ka.cmp(kb))
                    });
                    for item in items {
                        item.flatten(out);
                    }
                }
            }
        }
    }

    let mut root_items: Vec<ClusterNode> = Vec::new();
    let mut top_groups: BTreeMap<String, ClusterNode> = BTreeMap::new();
    for (pos, id) in cur.iter().enumerate() {
        if let Some(parent) = parent_by_id.get(id.as_str()).and_then(|p| *p) {
            let parts: Vec<&str> = parent.split("::").filter(|p| !p.is_empty()).collect();
            if let Some((&head, tail)) = parts.split_first() {
                let entry =
                    top_groups
                        .entry(head.to_string())
                        .or_insert_with(|| ClusterNode::Group {
                            key: head.to_string(),
                            children: BTreeMap::new(),
                            leaves: Vec::new(),
                        });
                entry.insert(tail, id.clone(), pos);
                continue;
            }
        }
        root_items.push(ClusterNode::Leaf {
            id: id.clone(),
            pos,
        });
    }
    root_items.extend(top_groups.into_values());
    root_items.sort_by(|a, b| {
        let (sa, ca, ma, ka) = a.stats();
        let (sb, cb, mb, kb) = b.stats();
        let mean_a = (sa as f64) / (ca as f64);
        let mean_b = (sb as f64) / (cb as f64);
        mean_a
            .partial_cmp(&mean_b)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| ma.cmp(&mb))
            .then_with(|| ka.cmp(kb))
    });

    let mut clustered = Vec::with_capacity(cur.len());
    for item in root_items {
        item.flatten(&mut clustered);
    }
    *cur = clustered;
}

/// Count edge crossings touching rank `r`: bilayer(r-1, r) + bilayer(r, r+1).
///
/// Used by the adjacent-transposition pass to decide whether a swap improves
/// the overall crossing count.
fn crossings_for_rank(
    rank_order: &BTreeMap<usize, Vec<String>>,
    below_neighbors: &BTreeMap<&str, Vec<&str>>,
    r: usize,
) -> usize {
    let mut total = 0usize;
    if r > 0 {
        if let (Some(top), Some(bot)) = (rank_order.get(&(r - 1)), rank_order.get(&r)) {
            total += bilayer_crossings(top, bot, below_neighbors);
        }
    }
    if let (Some(top), Some(bot)) = (rank_order.get(&r), rank_order.get(&(r + 1))) {
        total += bilayer_crossings(top, bot, below_neighbors);
    }
    total
}

/// Count edge crossings between two adjacent rank layers via inversion count.
///
/// `top_order` is the upper rank; `bot_order` the lower rank.
/// `edges_down` maps upper-rank node → list of lower-rank neighbours.
fn bilayer_crossings(
    top_order: &[String],
    bot_order: &[String],
    edges_down: &BTreeMap<&str, Vec<&str>>,
) -> usize {
    let bot_pos: BTreeMap<&str, usize> = bot_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let mut edge_targets: Vec<usize> = Vec::new();
    for top_id in top_order {
        if let Some(neighbors) = edges_down.get(top_id.as_str()) {
            let mut positions: Vec<usize> = neighbors
                .iter()
                .filter_map(|nb| bot_pos.get(*nb))
                .copied()
                .collect();
            positions.sort_unstable();
            edge_targets.extend(positions);
        }
    }
    count_inversions(&edge_targets)
}

/// Count inversions in a slice using merge-sort (O(n log n)).
///
/// Returns the inversion count AND the sorted version of the input so that
/// callers can use it in the merge step (standard merge-sort inversion
/// counting requires each half to be sorted before the cross-half comparison).
fn count_inversions_sorted(seq: &[usize]) -> (usize, Vec<usize>) {
    if seq.len() <= 1 {
        return (0, seq.to_vec());
    }
    let mid = seq.len() / 2;
    let (left_inv, left_sorted) = count_inversions_sorted(&seq[..mid]);
    let (right_inv, right_sorted) = count_inversions_sorted(&seq[mid..]);
    let mut inversions = left_inv + right_inv;
    // Merge step: count cross-half inversions and produce merged sorted output.
    let mut merged = Vec::with_capacity(seq.len());
    let (mut i, mut j) = (0, 0);
    while i < left_sorted.len() && j < right_sorted.len() {
        if left_sorted[i] <= right_sorted[j] {
            merged.push(left_sorted[i]);
            i += 1;
        } else {
            // All remaining elements in left are greater than right_sorted[j].
            inversions += left_sorted.len() - i;
            merged.push(right_sorted[j]);
            j += 1;
        }
    }
    merged.extend_from_slice(&left_sorted[i..]);
    merged.extend_from_slice(&right_sorted[j..]);
    (inversions, merged)
}

/// Count inversions in a slice using merge-sort (O(n log n)).
pub(super) fn count_inversions(seq: &[usize]) -> usize {
    count_inversions_sorted(seq).0
}

/// Barycenter using borrowed-str position map (for route_edges path)
#[allow(dead_code)]
fn barycenter(
    node: &str,
    neighbor_map: &BTreeMap<&str, Vec<&str>>,
    positions: &BTreeMap<&str, f64>,
) -> f64 {
    let Some(neighbors) = neighbor_map.get(node) else {
        return f64::MAX;
    };
    let known: Vec<f64> = neighbors
        .iter()
        .filter_map(|nb| positions.get(nb))
        .copied()
        .collect();
    if known.is_empty() {
        return f64::MAX;
    }
    known.iter().sum::<f64>() / known.len() as f64
}

/// Barycenter using owned-String position map (avoids borrow conflicts in sweeps).
fn barycenter_owned(
    node: &str,
    neighbor_map: &BTreeMap<&str, Vec<&str>>,
    positions: &BTreeMap<String, f64>,
) -> f64 {
    let Some(neighbors) = neighbor_map.get(node) else {
        return f64::MAX;
    };
    let known: Vec<f64> = neighbors
        .iter()
        .filter_map(|nb| positions.get(*nb))
        .copied()
        .collect();
    if known.is_empty() {
        return f64::MAX;
    }
    known.iter().sum::<f64>() / known.len() as f64
}

// ─────────────────────────────────────────────────────────────────────────────
