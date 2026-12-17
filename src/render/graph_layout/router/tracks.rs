//! Source-level port separation and non-collinear channel track allocation
//! for hierarchical orthogonal routing (`separate_channel_tracks` mode).

use super::tab_avoidance::{pick_tab_clear_corridor, PackageTabRect};
use crate::render::graph_layout::NodeSize;
use std::collections::{BTreeMap, BTreeSet};

/// Minimal edge metadata required by the separated-track planner.
#[derive(Debug, Clone)]
pub(in crate::render::graph_layout) struct TrackEdgeMeta {
    pub(in crate::render::graph_layout) edge_id: String,
    pub(in crate::render::graph_layout) src_id: String,
    pub(in crate::render::graph_layout) tgt_id: String,
    pub(in crate::render::graph_layout) src_rank: usize,
    pub(in crate::render::graph_layout) tgt_rank: usize,
    pub(in crate::render::graph_layout) src_cx: f64,
    pub(in crate::render::graph_layout) tgt_cx: f64,
}

/// Per-edge horizontal port offsets on source and target node edges.
#[derive(Debug, Default)]
pub(in crate::render::graph_layout) struct PortOffsets {
    pub(in crate::render::graph_layout) src_dx: BTreeMap<String, f64>,
    pub(in crate::render::graph_layout) tgt_dx: BTreeMap<String, f64>,
}

/// Compute non-overlapping source and target horizontal port offsets for all
/// cross-rank edges, sorted left-to-right by their opposite endpoint x to
/// avoid unnecessary crossings.
pub(in crate::render::graph_layout) fn compute_separated_port_offsets(
    edges: &[TrackEdgeMeta],
    node_by_id: &BTreeMap<&str, &NodeSize>,
    shared_source_port_edges: &BTreeSet<String>,
) -> PortOffsets {
    let mut out = PortOffsets::default();

    // Group cross-rank edges by (node_id, goes_down_side_key).
    // For sources: key = (src_id, goes_down) — downward exits bottom, upward exits top.
    // For targets: key = (tgt_id, goes_down) — downward enters top, upward enters bottom.
    let mut src_groups: BTreeMap<(String, bool), Vec<&TrackEdgeMeta>> = BTreeMap::new();
    let mut tgt_groups: BTreeMap<(String, bool), Vec<&TrackEdgeMeta>> = BTreeMap::new();

    for ei in edges {
        if ei.src_rank == ei.tgt_rank {
            continue;
        }
        let goes_down = ei.src_rank < ei.tgt_rank;
        src_groups
            .entry((ei.src_id.clone(), goes_down))
            .or_default()
            .push(ei);
        tgt_groups
            .entry((ei.tgt_id.clone(), goes_down))
            .or_default()
            .push(ei);
    }

    // Target-side port fan: separate every converging group of >= 2 edges.
    for ((node_id, _), mut group) in tgt_groups {
        if group.len() <= 1 {
            continue;
        }
        group.sort_by(|a, b| {
            let x_cmp = if (a.src_cx - b.src_cx).abs() <= 1.0 {
                // Equal-x sources (e.g. stacked User & Order both pointing to
                // Address): place the longer-span source on the outer port so
                // the shorter-span edge nests cleanly inside without crossing.
                let span_a = a.src_rank.abs_diff(a.tgt_rank);
                let span_b = b.src_rank.abs_diff(b.tgt_rank);
                if a.src_cx <= a.tgt_cx {
                    span_a.cmp(&span_b)
                } else {
                    span_b.cmp(&span_a)
                }
            } else {
                a.src_cx
                    .partial_cmp(&b.src_cx)
                    .unwrap_or(std::cmp::Ordering::Equal)
            };
            x_cmp.then_with(|| a.edge_id.cmp(&b.edge_id))
        });
        let node_w = node_by_id
            .get(node_id.as_str())
            .map(|n| n.width)
            .unwrap_or(150.0);
        let slots = distributed_port_offsets(group.len(), node_w);
        for (ei, dx) in group.into_iter().zip(slots) {
            out.tgt_dx.insert(ei.edge_id.clone(), dx);
        }
    }

    // Source-side port fan: separate diverging edges, collapsing >= 2 shared
    // marker edges (e.g. multiple `<|--` subclasses) into one shared slot so
    // UML inheritance trees retain a single unified hollow triangle.
    for ((node_id, _), group) in src_groups {
        if group.len() <= 1 {
            continue;
        }
        let shared_edges: Vec<&TrackEdgeMeta> = group
            .iter()
            .copied()
            .filter(|ei| shared_source_port_edges.contains(&ei.edge_id))
            .collect();
        let merge_shared = shared_edges.len() >= 2;

        // Build logical slots: each slot is (sort_key_x, sort_id, Vec<edge_id>).
        let mut logical_slots: Vec<(f64, String, Vec<String>)> = Vec::new();
        if merge_shared {
            let mean_x =
                shared_edges.iter().map(|e| e.tgt_cx).sum::<f64>() / (shared_edges.len() as f64);
            let mut ids: Vec<String> = shared_edges.iter().map(|e| e.edge_id.clone()).collect();
            ids.sort();
            let key_id = ids.first().cloned().unwrap_or_default();
            logical_slots.push((mean_x, key_id, ids));
            for ei in &group {
                if !shared_source_port_edges.contains(&ei.edge_id) {
                    logical_slots.push((ei.tgt_cx, ei.edge_id.clone(), vec![ei.edge_id.clone()]));
                }
            }
        } else {
            for ei in &group {
                logical_slots.push((ei.tgt_cx, ei.edge_id.clone(), vec![ei.edge_id.clone()]));
            }
        }

        if logical_slots.len() <= 1 {
            continue;
        }
        logical_slots.sort_by(|a, b| {
            a.0.partial_cmp(&b.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(&b.1))
        });

        let node_w = node_by_id
            .get(node_id.as_str())
            .map(|n| n.width)
            .unwrap_or(150.0);
        let slots = distributed_port_offsets(logical_slots.len(), node_w);
        for ((_, _, edge_ids), dx) in logical_slots.into_iter().zip(slots) {
            for edge_id in edge_ids {
                out.src_dx.insert(edge_id, dx);
            }
        }
    }

    out
}

/// Compute `n` symmetric horizontal port offsets centered at `0.0`, keeping
/// every port at least 16 px inside a node of width `node_w`.
fn distributed_port_offsets(n: usize, node_w: f64) -> Vec<f64> {
    if n <= 1 {
        return vec![0.0; n];
    }
    let usable_span = (node_w - 36.0).max(16.0);
    let max_half = usable_span / 2.0;
    let spacing = (usable_span / ((n - 1) as f64)).clamp(10.0, 24.0);
    let mut offsets = Vec::with_capacity(n);
    for idx in 0..n {
        let lane = (idx as f64) - ((n - 1) as f64) / 2.0;
        let dx = (lane * spacing).clamp(-max_half, max_half).round();
        offsets.push(dx);
    }
    offsets
}

/// One horizontal bend request in an inter-rank channel.
#[derive(Debug, Clone)]
pub(in crate::render::graph_layout) struct ChannelBend {
    pub(in crate::render::graph_layout) edge_id: String,
    pub(in crate::render::graph_layout) channel: usize,
    pub(in crate::render::graph_layout) x_min: f64,
    pub(in crate::render::graph_layout) x_max: f64,
    pub(in crate::render::graph_layout) top_x: Option<f64>,
    pub(in crate::render::graph_layout) bot_x: Option<f64>,
    pub(in crate::render::graph_layout) shared_bus_group: Option<String>,
}

/// Resolved per-(channel, edge_id) non-collinear y coordinate plus the track
/// indices used by `build_route_channels`.
#[derive(Debug, Default)]
pub(super) struct ChannelTrackPlan {
    pub(super) bend_y: BTreeMap<(usize, String), f64>,
    pub(super) edge_track: BTreeMap<String, usize>,
    pub(super) channel_max_track: BTreeMap<usize, usize>,
    pub(super) channel_y_by_track: BTreeMap<(usize, usize), f64>,
    pub(super) channel_edge_owners: BTreeMap<(usize, usize), Vec<String>>,
}

/// Inputs for planning non-collinear separated inter-rank channel tracks.
pub(super) struct TrackPlanInput<'a> {
    pub(super) bends: &'a [ChannelBend],
    pub(super) rank_bottom_y: &'a BTreeMap<usize, f64>,
    pub(super) rank_top_y: &'a BTreeMap<usize, f64>,
    pub(super) group_bounds: &'a BTreeMap<String, (f64, f64, f64, f64)>,
    pub(super) package_tabs: &'a [PackageTabRect],
    pub(super) package_header_clearance: f64,
    pub(super) desired_track_spacing: f64,
    pub(super) shared_source_port_edges: &'a BTreeSet<String>,
}

/// Assign dense track indices and strictly separated y coordinates for every
/// channel bend, avoiding package header bands and never clamping two distinct
/// tracks onto the same pixel row.
pub(super) fn plan_separated_channel_tracks(input: TrackPlanInput<'_>) -> ChannelTrackPlan {
    let TrackPlanInput {
        bends,
        rank_bottom_y,
        rank_top_y,
        group_bounds,
        package_tabs,
        package_header_clearance,
        desired_track_spacing,
        shared_source_port_edges,
    } = input;
    let mut plan = ChannelTrackPlan::default();
    let mut by_channel: BTreeMap<usize, Vec<&ChannelBend>> = BTreeMap::new();
    for bend in bends {
        by_channel.entry(bend.channel).or_default().push(bend);
    }

    for (ch, mut ch_bends) in by_channel {
        // Order deterministically by x-interval so shorter/leftmost bends take
        // upper tracks and long crossing sweeps stay visually clean.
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

        let ch_x_min = ch_bends
            .iter()
            .map(|b| b.x_min)
            .fold(f64::INFINITY, f64::min);
        let ch_x_max = ch_bends
            .iter()
            .map(|b| b.x_max)
            .fold(f64::NEG_INFINITY, f64::max);

        let bot = rank_bottom_y.get(&ch).copied().unwrap_or(0.0);
        let next_top = rank_top_y.get(&(ch + 1)).copied().unwrap_or(bot + 80.0);
        let (assigned_tracks, num_tracks) = assign_vcg_interval_tracks(&ch_bends);
        let has_start_triangle = ch_bends
            .iter()
            .any(|b| shared_source_port_edges.contains(&b.edge_id));
        let (band_top, band_bot) = select_clear_corridor(CorridorRequest {
            bot,
            next_top,
            ch_x_min,
            ch_x_max,
            group_bounds,
            package_tabs,
            header_clearance: package_header_clearance,
            num_tracks,
            has_start_triangle,
        });

        let ys = distribute_tracks_in_band(band_top, band_bot, num_tracks, desired_track_spacing);
        plan.channel_max_track
            .insert(ch, num_tracks.saturating_sub(1));

        for (track_idx, &y) in ys.iter().enumerate() {
            plan.channel_y_by_track.insert((ch, track_idx), y);
        }
        for (bend, track_idx) in ch_bends.into_iter().zip(assigned_tracks) {
            let y = ys
                .get(track_idx)
                .copied()
                .unwrap_or((band_top + band_bot) / 2.0);
            plan.bend_y.insert((ch, bend.edge_id.clone()), y);
            plan.edge_track
                .entry(bend.edge_id.clone())
                .or_insert(track_idx);
            let owners = plan.channel_edge_owners.entry((ch, track_idx)).or_default();
            if !owners.contains(&bend.edge_id) {
                owners.push(bend.edge_id.clone());
            }
        }
    }
    for owners in plan.channel_edge_owners.values_mut() {
        owners.sort();
    }

    plan
}

/// Assign track indices to channel bends using a Vertical Constraint Graph
/// (VCG) + disjoint-x interval packing (Left-Edge algorithm).
///
/// - If bend `i` enters from above at `x` (`top_x`) and bend `j` exits below
///   at the same `x` (`bot_x`), `i` MUST sit on a higher track (`track[i] <
///   track[j]`) so their vertical stubs never overlap collinearly.
/// - Bends whose horizontal intervals `[x_min - 12, x_max + 12]` do not
///   overlap and have no VCG conflict may share a track, keeping simple
///   fan-outs symmetric and preventing unnecessary track crowding.
pub(in crate::render::graph_layout) fn assign_vcg_interval_tracks(
    bends: &[&ChannelBend],
) -> (Vec<usize>, usize) {
    let m = bends.len();
    if m == 0 {
        return (Vec::new(), 0);
    }

    // Build VCG: i -> j when bends[i].top_x matches bends[j].bot_x.
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); m];
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); m];
    let mut in_deg: Vec<usize> = vec![0; m];
    for (i, bi) in bends.iter().enumerate() {
        let Some(tx) = bi.top_x else {
            continue;
        };
        for (j, bj) in bends.iter().enumerate() {
            if i == j {
                continue;
            }
            if let Some(bx) = bj.bot_x {
                if (tx - bx).abs() <= 2.5 {
                    succs[i].push(j);
                    preds[j].push(i);
                    in_deg[j] += 1;
                }
            }
        }
    }

    // Deterministic topological ordering (bends is already sorted by x_min, x_max, edge_id).
    let mut placed = vec![false; m];
    let mut order: Vec<usize> = Vec::with_capacity(m);
    for _ in 0..m {
        let next = (0..m)
            .find(|&i| !placed[i] && in_deg[i] == 0)
            .or_else(|| (0..m).find(|&i| !placed[i]));
        let Some(u) = next else {
            break;
        };
        placed[u] = true;
        order.push(u);
        for &v in &succs[u] {
            in_deg[v] = in_deg[v].saturating_sub(1);
        }
    }

    const X_CLEAR_PAD: f64 = 12.0;
    let mut assigned = vec![0usize; m];
    // Each placed entry stores (x_min, x_max, shared_bus_group).
    let mut track_intervals: Vec<Vec<(f64, f64, Option<&str>)>> = Vec::new();
    let mut done = vec![false; m];

    for u in order {
        let min_track = preds[u]
            .iter()
            .filter(|&&p| done[p])
            .map(|&p| assigned[p] + 1)
            .max()
            .unwrap_or(0);
        let u_lo = bends[u].x_min;
        let u_hi = bends[u].x_max;
        let u_bus = bends[u].shared_bus_group.as_deref();

        let mut chosen = None;
        for (t, ivals) in track_intervals.iter().enumerate().skip(min_track) {
            let conflicts = ivals.iter().any(|&(a, b, other_bus)| {
                let same_shared_bus = u_bus.is_some() && u_bus == other_bus;
                if same_shared_bus {
                    // Allow opposite-direction T-bar branches meeting only at
                    // their shared source port x (<= 0.5px overlap).
                    u_lo < b - 0.5 && u_hi > a + 0.5
                } else {
                    (u_lo - X_CLEAR_PAD) < b && (u_hi + X_CLEAR_PAD) > a
                }
            });
            if !conflicts {
                chosen = Some(t);
                break;
            }
        }
        let t = match chosen {
            Some(t) => t,
            None => {
                while track_intervals.len() < min_track {
                    track_intervals.push(Vec::new());
                }
                let idx = track_intervals.len();
                track_intervals.push(Vec::new());
                idx
            }
        };
        assigned[u] = t;
        done[u] = true;
        track_intervals[t].push((u_lo, u_hi, u_bus));
    }

    // Compact any unused intermediate tracks (rare, only possible on VCG cycles).
    let num_tracks = track_intervals.len().max(1);
    (assigned, num_tracks)
}

/// Select the widest clear vertical band inside `[bot, next_top]` that avoids
/// any lower-rank package header band overlapping `[ch_x_min, ch_x_max]` and
/// preserves clean vertical stub headroom for arrowheads and multiplicities.
struct CorridorRequest<'a> {
    bot: f64,
    next_top: f64,
    ch_x_min: f64,
    ch_x_max: f64,
    group_bounds: &'a BTreeMap<String, (f64, f64, f64, f64)>,
    package_tabs: &'a [PackageTabRect],
    header_clearance: f64,
    num_tracks: usize,
    has_start_triangle: bool,
}

fn select_clear_corridor(req: CorridorRequest<'_>) -> (f64, f64) {
    let CorridorRequest {
        bot,
        next_top,
        ch_x_min,
        ch_x_max,
        group_bounds,
        package_tabs,
        header_clearance,
        num_tracks,
        has_start_triangle,
    } = req;
    let gap = next_top - bot;
    if gap <= 8.0 {
        let mid = (bot + next_top) / 2.0;
        return (mid, mid);
    }

    // Find any group header band starting strictly inside the inter-rank gap
    // whose x-range intersects the horizontal sweeps in this channel.
    let mut intruding_header_top: Option<f64> = None;
    let mut intruding_header_bot: Option<f64> = None;
    let mut upper_frame_bot: Option<f64> = None;

    for &(gx, gy, gw, gh) in group_bounds.values() {
        let g_right = gx + gw;
        let g_bot = gy + gh;
        let x_overlaps = g_right >= ch_x_min && gx <= ch_x_max;
        if !x_overlaps {
            continue;
        }
        // Lower-rank package frame whose header starts inside (bot, next_top).
        if gy > bot && gy < next_top {
            intruding_header_top = Some(intruding_header_top.map_or(gy, |m: f64| m.min(gy)));
            let hb = (gy + header_clearance).min(next_top);
            intruding_header_bot = Some(intruding_header_bot.map_or(hb, |m: f64| m.max(hb)));
        }
        // Upper-rank package frame whose bottom finishes inside (bot, next_top).
        if g_bot > bot && g_bot < next_top {
            upper_frame_bot = Some(upper_frame_bot.map_or(g_bot, |m: f64| m.max(g_bot)));
        }
    }
    for tab in package_tabs {
        if tab.x2 + 6.0 >= ch_x_min
            && tab.x1 - 6.0 <= ch_x_max
            && tab.frame_y2 > bot
            && tab.frame_y2 < next_top
        {
            upper_frame_bot =
                Some(upper_frame_bot.map_or(tab.frame_y2, |m: f64| m.max(tab.frame_y2)));
        }
    }

    if let (Some(hdr_top), Some(hdr_bot)) = (intruding_header_top, intruding_header_bot) {
        // Candidate 1: inter-package corridor ABOVE the lower package frame top.
        // Prefer staying strictly below any upper package bottom border too when
        // enough open air exists (>= 16 px); otherwise use the full [bot+8, hdr_top-6].
        let full_upper_top = bot + 8.0;
        let upper_bot = hdr_top - 6.0;
        let clean_upper_top = upper_frame_bot
            .map(|ufb| {
                let candidate = ufb + 4.0;
                if upper_bot - candidate >= 16.0 {
                    candidate
                } else {
                    full_upper_top
                }
            })
            .unwrap_or(full_upper_top);
        let upper_span = upper_bot - clean_upper_top;

        // Candidate 2: corridor BELOW the lower package header band, keeping at
        // least 14 px above `next_top` so arrowheads are never squashed.
        let lower_top = hdr_bot + 4.0;
        let lower_bot = next_top - 14.0;
        let lower_span = lower_bot - lower_top;

        if upper_span >= lower_span && upper_span >= 4.0 {
            return (clean_upper_top, upper_bot);
        }
        if lower_span >= 4.0 {
            return (lower_top, lower_bot);
        }
        if let Some(band) = pick_tab_clear_corridor(bot, next_top, ch_x_min, ch_x_max, package_tabs)
        {
            return band;
        }
        // Fallback when both are tight: stay above the header top.
        if upper_bot > full_upper_top {
            return (full_upper_top, upper_bot);
        }
    } else if let Some(band) =
        pick_tab_clear_corridor(bot, next_top, ch_x_min, ch_x_max, package_tabs)
    {
        return band;
    }

    // Reserve vertical stub headroom for start markers, multiplicities, and
    // end arrowheads while keeping multi-track bands non-collinear.
    let (stub_top, stub_bot) = if gap >= 44.0 {
        (18.0, 16.0)
    } else if gap >= 28.0 {
        if has_start_triangle {
            (18.0, 10.0)
        } else {
            (12.0, 12.0)
        }
    } else if gap >= 16.0 {
        (gap * 0.45, gap * 0.35)
    } else {
        (4.0, 4.0)
    };
    let mut top = bot + stub_top;
    let mut bottom = (next_top - stub_bot).max(top);
    let min_band = (num_tracks.saturating_sub(1) as f64) * 7.0;
    if bottom - top < min_band {
        let top_pad = if has_start_triangle || gap >= 40.0 {
            18.0
        } else if gap >= 30.0 {
            15.0
        } else {
            5.0
        };
        let bot_pad = if gap >= 36.0 { 12.0 } else { 5.0 };
        let min_top = (bot + top_pad).min(next_top - 5.0);
        let max_bot = (next_top - bot_pad).max(min_top);
        let target_span = min_band.min(max_bot - min_top);
        let center =
            ((top + bottom) / 2.0).clamp(min_top + target_span / 2.0, max_bot - target_span / 2.0);
        top = (center - target_span / 2.0).max(min_top);
        bottom = (top + target_span).min(max_bot);
    }
    (top, bottom)
}

/// Distribute `k` tracks symmetrically across `[band_top, band_bot]`, adapting
/// spacing downward if `k` is large so distinct tracks NEVER collapse onto the
/// same pixel row.
fn distribute_tracks_in_band(
    band_top: f64,
    band_bot: f64,
    k: usize,
    desired_step: f64,
) -> Vec<f64> {
    if k == 0 {
        return Vec::new();
    }
    let mid = (band_top + band_bot) / 2.0;
    if k == 1 || band_bot <= band_top {
        return vec![mid.round(); k];
    }
    let span = band_bot - band_top;
    let max_step = desired_step.max(10.0);
    let step = (span / ((k - 1) as f64)).min(max_step);
    let used = step * ((k - 1) as f64);
    let start = mid - used / 2.0;
    (0..k)
        .map(|i| (start + (i as f64) * step).round())
        .collect()
}
