use super::router::{
    assign_vcg_interval_tracks, compute_separated_port_offsets, ChannelBend, TrackEdgeMeta,
};
use super::{EdgeSpec, NodeSize};
use crate::render::layout_constants::COMPONENT_BOX_WIDTH;
use std::collections::{BTreeMap, BTreeSet};

/// Estimate the number of separated horizontal tracks required in each
/// inter-row channel `(r, r + 1)` using the router's exact port-fanning and
/// VCG + Left-Edge interval packing rules (which depend only on visual row
/// indices and horizontal positions).
pub(super) fn estimate_channel_track_counts(
    num_rows: usize,
    edges: &[EdgeSpec],
    reversed_edges: &BTreeSet<String>,
    node_by_id: &BTreeMap<&str, &NodeSize>,
    node_horiz: &BTreeMap<&str, (usize, f64, f64)>,
    shared_source_port_edges: &BTreeSet<String>,
) -> Vec<usize> {
    let mut counts = vec![0usize; num_rows.saturating_sub(1)];
    if counts.is_empty() {
        return counts;
    }

    let mut metas: Vec<TrackEdgeMeta> = Vec::new();
    for e in edges {
        if e.from == e.to {
            continue;
        }
        let (src_id, tgt_id) = if reversed_edges.contains(&e.id) {
            (e.to.as_str(), e.from.as_str())
        } else {
            (e.from.as_str(), e.to.as_str())
        };
        let Some(&(src_rank, _, src_cx)) = node_horiz.get(src_id) else {
            continue;
        };
        let Some(&(tgt_rank, _, tgt_cx)) = node_horiz.get(tgt_id) else {
            continue;
        };
        metas.push(TrackEdgeMeta {
            edge_id: e.id.clone(),
            src_id: src_id.to_string(),
            tgt_id: tgt_id.to_string(),
            src_rank,
            tgt_rank,
            src_cx,
            tgt_cx,
        });
    }

    let port_offsets = compute_separated_port_offsets(&metas, node_by_id, shared_source_port_edges);

    let column_blocked = |x: f64, lo_r: usize, hi_r: usize| -> bool {
        node_horiz.iter().any(|(&id, &(r, nx, _))| {
            if r <= lo_r || r >= hi_r {
                return false;
            }
            let w = node_by_id
                .get(id)
                .map(|n| n.width)
                .unwrap_or(COMPONENT_BOX_WIDTH as f64);
            x >= nx - 4.0 && x <= nx + w + 4.0
        })
    };

    let mut by_channel: BTreeMap<usize, Vec<ChannelBend>> = BTreeMap::new();
    for m in &metas {
        let src_px = m.src_cx + port_offsets.src_dx.get(&m.edge_id).copied().unwrap_or(0.0);
        let tgt_px = m.tgt_cx + port_offsets.tgt_dx.get(&m.edge_id).copied().unwrap_or(0.0);
        let shared_bus = shared_source_port_edges
            .contains(&m.edge_id)
            .then(|| m.src_id.clone());

        if m.src_rank == m.tgt_rank {
            if m.src_rank < counts.len() {
                by_channel.entry(m.src_rank).or_default().push(ChannelBend {
                    edge_id: m.edge_id.clone(),
                    channel: m.src_rank,
                    x_min: src_px.min(tgt_px),
                    x_max: src_px.max(tgt_px),
                    top_x: Some(src_px),
                    bot_x: None,
                    shared_bus_group: None,
                });
            }
            continue;
        }
        let goes_down = m.src_rank < m.tgt_rank;
        let (min_r, max_r) = if goes_down {
            (m.src_rank, m.tgt_rank)
        } else {
            (m.tgt_rank, m.src_rank)
        };
        let column_aligned = (src_px - tgt_px).abs() <= 4.0;
        if column_aligned {
            if max_r - min_r > 1 && column_blocked(src_px, min_r, max_r) {
                let detour_x = src_px + 24.0;
                by_channel.entry(min_r).or_default().push(ChannelBend {
                    edge_id: m.edge_id.clone(),
                    channel: min_r,
                    x_min: src_px.min(detour_x),
                    x_max: src_px.max(detour_x),
                    top_x: Some(src_px),
                    bot_x: Some(detour_x),
                    shared_bus_group: shared_bus,
                });
                if max_r - 1 < counts.len() {
                    by_channel.entry(max_r - 1).or_default().push(ChannelBend {
                        edge_id: m.edge_id.clone(),
                        channel: max_r - 1,
                        x_min: tgt_px.min(detour_x),
                        x_max: tgt_px.max(detour_x),
                        top_x: Some(detour_x),
                        bot_x: Some(tgt_px),
                        shared_bus_group: None,
                    });
                }
            }
            continue;
        }
        let (top_x, bot_x) = if goes_down {
            (Some(src_px), Some(tgt_px))
        } else {
            (Some(tgt_px), Some(src_px))
        };
        by_channel.entry(min_r).or_default().push(ChannelBend {
            edge_id: m.edge_id.clone(),
            channel: min_r,
            x_min: src_px.min(tgt_px),
            x_max: src_px.max(tgt_px),
            top_x,
            bot_x,
            shared_bus_group: shared_bus,
        });
        if max_r - min_r > 1 && column_blocked(tgt_px, min_r, max_r) && max_r - 1 < counts.len() {
            let detour_x = tgt_px + 24.0;
            by_channel.entry(max_r - 1).or_default().push(ChannelBend {
                edge_id: m.edge_id.clone(),
                channel: max_r - 1,
                x_min: tgt_px.min(detour_x),
                x_max: tgt_px.max(detour_x),
                top_x: Some(detour_x),
                bot_x,
                shared_bus_group: None,
            });
        }
    }

    for (ch, mut ch_bends) in by_channel {
        if ch >= counts.len() {
            continue;
        }
        ch_bends.sort_by(|a, b| {
            a.x_min
                .partial_cmp(&b.x_min)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    a.x_max
                        .partial_cmp(&b.x_max)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.edge_id.cmp(&b.edge_id))
        });
        let refs: Vec<&ChannelBend> = ch_bends.iter().collect();
        let (_, num_tracks) = assign_vcg_interval_tracks(&refs);
        counts[ch] = num_tracks;
    }

    counts
}
