//! Package-tab geometry and vertical-drop tab-avoidance routing.
//!
//! Class diagrams draw opaque white package header tabs on the top-left of
//! `package` / `rectangle` group frames. This module computes those exact tab
//! rectangles from layout positions and keeps routed edge drops clear of every
//! tab via two general geometric strategies:
//!
//! - **Case A (shifted target ports):** When a target node's top edge sits
//!   beneath a package tab and still has enough clear top-edge span right of
//!   the tab for all incoming top-side ports, distribute them across the clear
//!   span with zero extra bends.
//! - **Case B (interior-corridor detour):** When the clear span is too narrow
//!   (wide tab, narrow node, high fan-in, or stacked nested tabs), route any
//!   vertical segment intersecting a padded tab around the tab on a unique
//!   vertical lane and into the interior corridor below the tab.

use super::tracks::TrackEdgeMeta;
use crate::render::graph_layout::NodeSize;
use std::collections::BTreeMap;

const TAB_X_PAD: f64 = 6.0;
const TAB_CLEAR_GAP: f64 = 10.0;
const PORT_CORNER_INSET: f64 = 14.0;
const MIN_SHIFTED_PORT_SPACING: f64 = 14.0;
const MAX_SHIFTED_PORT_SPACING: f64 = 24.0;
const DETOUR_LANE_STEP: f64 = 12.0;

/// Metadata describing one opaque group/package header tab in layout coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupTabSpec {
    pub scope: String,
    pub member_ids: Vec<String>,
    pub depth: usize,
    pub max_depth: usize,
    pub label_len: usize,
    pub base_pad: i32,
    pub depth_outset: i32,
    pub tab_height: i32,
    pub label_gap: i32,
}

/// Resolved axis-aligned rectangle of one rendered package tab plus its outer frame bottom.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::render::graph_layout) struct PackageTabRect {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
    pub frame_y2: f64,
}

/// Compute exact rendered package tab rectangles matching `group_frames.rs`.
pub(in crate::render::graph_layout) fn compute_package_tab_rects(
    specs: &[GroupTabSpec],
    nodes: &[NodeSize],
    positions: &BTreeMap<String, (f64, f64)>,
) -> Vec<PackageTabRect> {
    if specs.is_empty() {
        return Vec::new();
    }
    let node_by_id: BTreeMap<&str, &NodeSize> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut tabs = Vec::with_capacity(specs.len());
    for spec in specs {
        let (mut gx_min, mut gy_min, mut gx_max, mut gy_max) =
            (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for mid in &spec.member_ids {
            let (Some(&(px, py)), Some(node)) =
                (positions.get(mid.as_str()), node_by_id.get(mid.as_str()))
            else {
                continue;
            };
            let (x, y, w, h) = (px as i32, py as i32, node.width as i32, node.height as i32);
            gx_min = gx_min.min(x);
            gy_min = gy_min.min(y);
            gx_max = gx_max.max(x + w);
            gy_max = gy_max.max(y + h);
        }
        if gx_min == i32::MAX {
            continue;
        }
        let depth_outset = (spec.max_depth.saturating_sub(spec.depth) as i32) * spec.depth_outset;
        let pad = spec.base_pad + depth_outset;
        let label_header = spec.tab_height + spec.label_gap + depth_outset;
        let fx = gx_min - pad;
        let fy = gy_min - pad - label_header;
        let fw = (gx_max - gx_min) + pad * 2;
        let fh = (gy_max - gy_min) + pad * 2 + label_header;
        let tab_w = ((spec.label_len as i32) * 8 + 16).max(60).min(fw);
        tabs.push(PackageTabRect {
            x1: fx as f64,
            y1: fy as f64,
            x2: (fx + tab_w) as f64,
            y2: (fy + spec.tab_height) as f64,
            frame_y2: (fy + fh) as f64,
        });
    }
    tabs
}

/// Case A: shift top-side target ports to the clear span right of any package
/// tab sitting directly above a target node whenever all `k` incoming ports fit
/// cleanly without adding extra bends.
pub(in crate::render::graph_layout) fn shift_target_ports_around_tabs(
    metas: &[TrackEdgeMeta],
    node_by_id: &BTreeMap<&str, &NodeSize>,
    positions: &BTreeMap<String, (f64, f64)>,
    tabs: &[PackageTabRect],
    tgt_dx: &mut BTreeMap<String, f64>,
) {
    if tabs.is_empty() {
        return;
    }
    let mut incoming_top: BTreeMap<&str, Vec<&TrackEdgeMeta>> = BTreeMap::new();
    for meta in metas {
        if meta.src_rank < meta.tgt_rank {
            incoming_top
                .entry(meta.tgt_id.as_str())
                .or_default()
                .push(meta);
        }
    }

    for (tgt_id, mut group) in incoming_top {
        let (Some(&(nx, ny)), Some(node)) = (positions.get(tgt_id), node_by_id.get(tgt_id)) else {
            continue;
        };
        let nw = node.width;
        let n_cx = nx + nw / 2.0;

        let mut max_tab_x2 = f64::NEG_INFINITY;
        let mut any_blocked = false;
        for &tab in tabs {
            if tab.y2 >= ny || tab.x1 - TAB_X_PAD >= nx + nw || tab.x2 + TAB_X_PAD <= nx {
                continue;
            }
            let mut crosses = false;
            for ei in &group {
                let Some(&(_, sy)) = positions.get(ei.src_id.as_str()) else {
                    continue;
                };
                let sh = node_by_id
                    .get(ei.src_id.as_str())
                    .map(|n| n.height)
                    .unwrap_or(0.0);
                if sy + sh >= tab.y2 {
                    continue;
                }
                crosses = true;
                let px = n_cx + tgt_dx.get(&ei.edge_id).copied().unwrap_or(0.0);
                if px >= tab.x1 - TAB_X_PAD && px <= tab.x2 + TAB_X_PAD {
                    any_blocked = true;
                }
            }
            if crosses {
                max_tab_x2 = max_tab_x2.max(tab.x2);
            }
        }
        if !any_blocked || !max_tab_x2.is_finite() {
            continue;
        }

        let clear_l = (nx + PORT_CORNER_INSET).max(max_tab_x2 + TAB_CLEAR_GAP);
        let clear_r = nx + nw - PORT_CORNER_INSET;
        let k = group.len();
        if k == 1 {
            if clear_l <= clear_r {
                tgt_dx.insert(
                    group[0].edge_id.clone(),
                    ((clear_l + clear_r) / 2.0).round() - n_cx,
                );
            }
            continue;
        }
        if clear_r - clear_l < ((k - 1) as f64) * MIN_SHIFTED_PORT_SPACING {
            continue;
        }

        // Preserve existing left-to-right target port ordering from `tracks.rs`.
        group.sort_by(|a, b| {
            let da = tgt_dx.get(&a.edge_id).copied().unwrap_or(0.0);
            let db = tgt_dx.get(&b.edge_id).copied().unwrap_or(0.0);
            da.partial_cmp(&db)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    a.src_cx
                        .partial_cmp(&b.src_cx)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| a.edge_id.cmp(&b.edge_id))
        });

        let step = ((clear_r - clear_l) / ((k - 1) as f64)).min(MAX_SHIFTED_PORT_SPACING);
        let start_x = (clear_l + clear_r) / 2.0 - step * ((k - 1) as f64) / 2.0;
        for (idx, ei) in group.into_iter().enumerate() {
            let port_x = (start_x + (idx as f64) * step)
                .clamp(clear_l, clear_r)
                .round();
            tgt_dx.insert(ei.edge_id.clone(), port_x - n_cx);
        }
    }
}

/// Pick the widest tab-free vertical band inside `[bot, next_top]` when
/// `group_bounds` over-reserves a nested header gap.
pub(in crate::render::graph_layout) fn pick_tab_clear_corridor(
    bot: f64,
    next_top: f64,
    ch_x_min: f64,
    ch_x_max: f64,
    tabs: &[PackageTabRect],
) -> Option<(f64, f64)> {
    let mut tab_top: Option<f64> = None;
    let mut tab_bot: Option<f64> = None;
    for tab in tabs {
        if tab.x2 + TAB_X_PAD < ch_x_min || tab.x1 - TAB_X_PAD > ch_x_max {
            continue;
        }
        if tab.y2 > bot && tab.y1 < next_top {
            let t_top = tab.y1.max(bot);
            let t_bot = tab.y2.min(next_top);
            tab_top = Some(tab_top.map_or(t_top, |m: f64| m.min(t_top)));
            tab_bot = Some(tab_bot.map_or(t_bot, |m: f64| m.max(t_bot)));
        }
    }
    let (tt, tb) = (tab_top?, tab_bot?);
    let above = (bot + 8.0, tt - 6.0);
    let below = (tb + 6.0, next_top - 14.0);
    let (above_span, below_span) = (above.1 - above.0, below.1 - below.0);
    if above_span >= below_span && above_span >= 4.0 {
        Some(above)
    } else if below_span >= 4.0 {
        Some(below)
    } else {
        None
    }
}

struct DetourEnv<'a> {
    tabs: &'a [PackageTabRect],
    node_rects: Vec<(f64, f64, f64, f64)>,
    occ_vert: Vec<(usize, f64, f64, f64)>,
    occ_horiz: Vec<(usize, f64, f64, f64)>,
}

/// Case B: detour any remaining vertical segment intersecting a padded package
/// tab around the tab into the clear interior corridor below the tab.
///
/// Paths must be in layout-time top-to-bottom order (before any reversed flip).
pub(in crate::render::graph_layout) fn detour_vertical_segments_around_tabs(
    paths: &mut [(String, Vec<(f64, f64)>)],
    nodes: &[NodeSize],
    positions: &BTreeMap<String, (f64, f64)>,
    tabs: &[PackageTabRect],
) {
    if tabs.is_empty() {
        return;
    }
    let node_rects = nodes
        .iter()
        .filter_map(|n| {
            positions
                .get(n.id.as_str())
                .map(|&(x, y)| (x, y, x + n.width, y + n.height))
        })
        .collect();
    let mut env = DetourEnv {
        tabs,
        node_rects,
        occ_vert: Vec::new(),
        occ_horiz: Vec::new(),
    };
    for (edge_idx, (_, pts)) in paths.iter().enumerate() {
        collect_segments(edge_idx, pts, &mut env.occ_vert, &mut env.occ_horiz);
    }

    for (edge_idx, (_, path)) in paths.iter_mut().enumerate() {
        if path.len() < 2 {
            continue;
        }
        let simplified = simplify_collinear(path);
        if !path_hits_any_tab(&simplified, tabs) {
            continue;
        }
        env.occ_vert.retain(|s| s.0 != edge_idx);
        env.occ_horiz.retain(|s| s.0 != edge_idx);

        let mut new_pts = Vec::with_capacity(simplified.len() + 4);
        new_pts.push(simplified[0]);
        for seg_idx in 0..simplified.len() - 1 {
            let (p0, p1) = (simplified[seg_idx], simplified[seg_idx + 1]);
            if (p0.0 - p1.0).abs() > 0.5 || p1.1 <= p0.1 + 0.5 {
                new_pts.push(p1);
                continue;
            }
            let (px, y_top, y_bot) = (p0.0, p0.1, p1.1);
            let blocking: Vec<PackageTabRect> = tabs
                .iter()
                .copied()
                .filter(|t| {
                    px >= t.x1 - TAB_X_PAD && px <= t.x2 + TAB_X_PAD && y_top < t.y2 && y_bot > t.y1
                })
                .collect();
            if blocking.is_empty() {
                new_pts.push(p1);
                continue;
            }

            let top_y1 = blocking.iter().map(|t| t.y1).fold(f64::INFINITY, f64::min);
            let bot_y2 = blocking
                .iter()
                .map(|t| t.y2)
                .fold(f64::NEG_INFINITY, f64::max);
            let max_x2 = blocking
                .iter()
                .map(|t| t.x2)
                .fold(f64::NEG_INFINITY, f64::max);
            let min_x1 = blocking.iter().map(|t| t.x1).fold(f64::INFINITY, f64::min);

            let y_inner_lo = bot_y2 + 8.0;
            let y_inner_hi = (y_bot - 12.0).max(y_inner_lo);
            let prev_is_horiz = new_pts.len() >= 2
                && (new_pts[new_pts.len() - 2].1 - y_top).abs() <= 0.5
                && y_top < top_y1;
            let probe_y_start = if prev_is_horiz {
                y_top
            } else {
                pick_y_above(
                    y_top,
                    top_y1,
                    seg_idx == 0,
                    &env,
                    px,
                    max_x2 + TAB_CLEAR_GAP,
                )
            };
            let detour_x = pick_clear_detour_x(px, min_x1, max_x2, probe_y_start, y_inner_hi, &env);
            let y_inner = pick_clear_horiz_y(
                y_inner_lo,
                y_inner_hi,
                px.min(detour_x),
                px.max(detour_x),
                &env.occ_horiz,
                8.0,
            );
            let can_reuse_prev = prev_is_horiz && {
                let prev_x = new_pts[new_pts.len() - 2].0;
                !horiz_conflicts(
                    y_top,
                    prev_x.min(detour_x),
                    prev_x.max(detour_x),
                    &env.occ_horiz,
                    2.0,
                )
            };
            let next_clear_horiz = simplified.get(seg_idx + 2).is_some_and(|&p2| {
                (p2.1 - y_bot).abs() <= 0.5
                    && y_bot >= bot_y2 + 6.0
                    && !horiz_conflicts(
                        y_bot,
                        detour_x.min(p2.0),
                        detour_x.max(p2.0),
                        &env.occ_horiz,
                        2.0,
                    )
            });

            if can_reuse_prev {
                new_pts.pop();
                new_pts.push((detour_x, y_top));
            } else {
                let y_above = pick_y_above(y_top, top_y1, seg_idx == 0, &env, px, detour_x);
                new_pts.push((px, y_above));
                new_pts.push((detour_x, y_above));
            }
            if next_clear_horiz {
                new_pts.push((detour_x, y_bot));
            } else {
                new_pts.push((detour_x, y_inner));
                new_pts.push((px, y_inner));
                new_pts.push(p1);
            }
        }
        new_pts.dedup();
        collect_segments(edge_idx, &new_pts, &mut env.occ_vert, &mut env.occ_horiz);
        *path = new_pts;
    }
}

fn path_hits_any_tab(pts: &[(f64, f64)], tabs: &[PackageTabRect]) -> bool {
    pts.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        (a.0 - b.0).abs() <= 0.5 && {
            let (px, y_lo, y_hi) = (a.0, a.1.min(b.1), a.1.max(b.1));
            tabs.iter().any(|t| {
                px >= t.x1 - TAB_X_PAD && px <= t.x2 + TAB_X_PAD && y_lo < t.y2 && y_hi > t.y1
            })
        }
    })
}

fn simplify_collinear(pts: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::with_capacity(pts.len());
    for &p in pts {
        if out
            .last()
            .is_some_and(|&l| (l.0 - p.0).abs() <= 0.5 && (l.1 - p.1).abs() <= 0.5)
        {
            continue;
        }
        while out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let same_x = (a.0 - b.0).abs() <= 0.5 && (b.0 - p.0).abs() <= 0.5;
            let same_y = (a.1 - b.1).abs() <= 0.5 && (b.1 - p.1).abs() <= 0.5;
            if same_x || same_y {
                out.pop();
            } else {
                break;
            }
        }
        out.push(p);
    }
    out
}

fn collect_segments(
    edge_idx: usize,
    pts: &[(f64, f64)],
    occ_vert: &mut Vec<(usize, f64, f64, f64)>,
    occ_horiz: &mut Vec<(usize, f64, f64, f64)>,
) {
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if (a.0 - b.0).abs() <= 0.5 && (a.1 - b.1).abs() > 0.5 {
            occ_vert.push((edge_idx, a.0, a.1.min(b.1), a.1.max(b.1)));
        } else if (a.1 - b.1).abs() <= 0.5 && (a.0 - b.0).abs() > 0.5 {
            occ_horiz.push((edge_idx, a.1, a.0.min(b.0), a.0.max(b.0)));
        }
    }
}

fn horiz_conflicts(
    y: f64,
    x_lo: f64,
    x_hi: f64,
    occ_horiz: &[(usize, f64, f64, f64)],
    y_tol: f64,
) -> bool {
    occ_horiz
        .iter()
        .any(|&(_, oy, ox1, ox2)| (y - oy).abs() <= y_tol && x_lo < ox2 + 2.0 && x_hi > ox1 - 2.0)
}

fn pick_clear_horiz_y(
    y_lo: f64,
    y_hi: f64,
    x_lo: f64,
    x_hi: f64,
    occ_horiz: &[(usize, f64, f64, f64)],
    step: f64,
) -> f64 {
    if y_hi <= y_lo {
        return y_lo.round();
    }
    for try_step in [step, 6.0, 4.0] {
        let mut y = y_lo;
        while y <= y_hi + 0.5 {
            let cy = y.min(y_hi).round();
            if !horiz_conflicts(cy, x_lo, x_hi, occ_horiz, 3.0) {
                return cy;
            }
            y += try_step;
        }
    }
    ((y_lo + y_hi) / 2.0).round()
}

fn pick_y_above(
    y_top: f64,
    top_tab_y1: f64,
    starts_at_source: bool,
    env: &DetourEnv<'_>,
    px: f64,
    detour_x: f64,
) -> f64 {
    let mut lo = y_top + if starts_at_source { 14.0 } else { 8.0 };
    let hi = (top_tab_y1 - 6.0).max(y_top + 4.0);
    for t in env.tabs {
        if t.frame_y2 > lo && t.frame_y2 + 8.0 <= hi {
            lo = t.frame_y2 + 8.0;
        }
    }
    if lo > hi {
        lo = ((y_top + top_tab_y1) / 2.0).min(hi);
    }
    pick_clear_horiz_y(
        lo,
        hi,
        px.min(detour_x),
        px.max(detour_x),
        &env.occ_horiz,
        8.0,
    )
}

fn pick_clear_detour_x(
    px: f64,
    min_tab_x1: f64,
    max_tab_x2: f64,
    y_lo: f64,
    y_hi: f64,
    env: &DetourEnv<'_>,
) -> f64 {
    let is_clear = |cand_x: f64| -> bool {
        let hits_tab = env.tabs.iter().any(|t| {
            cand_x >= t.x1 - TAB_X_PAD && cand_x <= t.x2 + TAB_X_PAD && y_lo < t.y2 && y_hi > t.y1
        });
        let hits_node = env.node_rects.iter().any(|&(nx1, ny1, nx2, ny2)| {
            cand_x >= nx1 - 6.0 && cand_x <= nx2 + 6.0 && y_lo < ny2 && y_hi > ny1
        });
        let hits_vert = env.occ_vert.iter().any(|&(_, vx, vy1, vy2)| {
            (cand_x - vx).abs() < DETOUR_LANE_STEP - 1.0 && y_lo < vy2 && y_hi > vy1
        });
        !hits_tab && !hits_node && !hits_vert
    };

    let right_cand = (0..32)
        .map(|lane| (max_tab_x2 + TAB_CLEAR_GAP + (lane as f64) * DETOUR_LANE_STEP).round())
        .find(|&c| is_clear(c));
    let left_cand = (0..32)
        .map(|lane| (min_tab_x1 - TAB_CLEAR_GAP - (lane as f64) * DETOUR_LANE_STEP).round())
        .take_while(|&c| c >= 12.0)
        .find(|&c| is_clear(c));

    match (right_cand, left_cand) {
        (Some(r), Some(l)) if (r - px).abs() <= (l - px).abs() + 24.0 => r,
        (Some(_), Some(l)) => l,
        (Some(r), None) => r,
        (None, Some(l)) => l,
        (None, None) => (max_tab_x2 + TAB_CLEAR_GAP).round(),
    }
}
