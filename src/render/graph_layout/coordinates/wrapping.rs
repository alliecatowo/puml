use super::NodeSize;
use std::collections::BTreeMap;

/// Partition an overly wide single rank into balanced multi-row bands while
/// preserving node order (and keeping consecutive same-group runs intact when
/// each group fits within `max_width`).
pub(super) fn wrap_rank_balanced(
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
