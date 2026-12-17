use std::collections::BTreeMap;

use crate::render_core::{Rect, RouteChannel};

use super::routing::{dedup_collinear_pts, to_f64_pts};
use super::types::{CombSide, OtherRel, UsecaseRouteInput};

const CROSS_GAP_TRACK_STEP: i32 = 14;

pub(super) fn route_usecase_links(
    input: &UsecaseRouteInput<'_>,
    other_rels: &[OtherRel],
    edge_paths: &mut BTreeMap<String, Vec<(f64, f64)>>,
    route_channels: &mut BTreeMap<String, RouteChannel>,
) {
    // Route usecase ↔ usecase (and note) relations.
    // Pre-count outgoing downward fan per source node (for Regime 1 trees like 03_extends_includes).
    let mut down_fan_by_src: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, r) in other_rels.iter().enumerate() {
        let (Some(fb), Some(tb)) = (
            input.node_boxes.get(&r.from_id),
            input.node_boxes.get(&r.to_id),
        ) else {
            continue;
        };
        let fc = input.node_col.get(&r.from_id).copied();
        let tc = input.node_col.get(&r.to_id).copied();
        let same_frame = fc.is_some() && fc == tc;
        if (same_frame || input.columns.iter().all(|c| c.frame_rect.is_none()))
            && tb.y >= fb.y + fb.h
        {
            down_fan_by_src
                .entry(r.from_id.clone())
                .or_default()
                .push(idx);
        }
    }
    let mut src_port_x: BTreeMap<usize, i32> = BTreeMap::new();
    for (src_id, indices) in &down_fan_by_src {
        if indices.len() <= 1 {
            continue;
        }
        let Some(fb) = input.node_boxes.get(src_id) else {
            continue;
        };
        let f_cx = fb.x + fb.w / 2;
        let lo_x = fb.x + 18;
        let hi_x = fb.x + fb.w - 18;
        let mut sorted = indices.clone();
        sorted.sort_by_key(|&i| {
            input
                .node_boxes
                .get(&other_rels[i].to_id)
                .map(|b| b.x + b.w / 2)
                .unwrap_or(0)
        });
        // If one target's center sits inside the source node's bottom span,
        // anchor that edge straight down to its target cx and fan left/right
        // siblings strictly on either side so no horizontal arm crosses it.
        let center_slot = sorted
            .iter()
            .enumerate()
            .filter_map(|(slot, &i)| {
                let t_cx = input
                    .node_boxes
                    .get(&other_rels[i].to_id)
                    .map(|b| b.x + b.w / 2)?;
                if t_cx >= lo_x && t_cx <= hi_x {
                    Some((slot, t_cx, (t_cx - f_cx).abs()))
                } else {
                    None
                }
            })
            .min_by_key(|&(_, _, dist)| dist);
        let step = 20;
        if let Some((c_slot, c_x, _)) = center_slot {
            for (slot, &i) in sorted.iter().enumerate() {
                let px = (c_x + (slot as i32 - c_slot as i32) * step).clamp(lo_x, hi_x);
                src_port_x.insert(i, px);
            }
        } else {
            let n = sorted.len() as i32;
            let start = f_cx - ((n - 1) * step) / 2;
            for (slot, &i) in sorted.iter().enumerate() {
                src_port_x.insert(i, (start + slot as i32 * step).clamp(lo_x, hi_x));
            }
        }
    }

    let mut gap_tracks_used: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut cross_channel_edges: BTreeMap<String, (Rect, Vec<String>)> = BTreeMap::new();
    let mut bypass_count: i32 = 0;

    for (idx, r) in other_rels.iter().enumerate() {
        let (Some(fb), Some(tb)) = (
            input.node_boxes.get(&r.from_id),
            input.node_boxes.get(&r.to_id),
        ) else {
            continue;
        };
        let Some(gl_edge) = input.gl_edges.get(r.rel_idx) else {
            continue;
        };
        let f_cx = fb.x + fb.w / 2;
        let f_cy = fb.y + fb.h / 2;
        let t_cx = tb.x + tb.w / 2;
        let t_cy = tb.y + tb.h / 2;
        let fc = input.node_col.get(&r.from_id).copied();
        let tc = input.node_col.get(&r.to_id).copied();

        let pts = match (fc, tc) {
            // Same top-level column: vertical chain, horizontal sibling-subframe
            // jump, or vertical bypass around intermediate obstacles.
            (Some(c1), Some(c2)) if c1 == c2 => {
                let horiz_separated_lr = fb.x + fb.w + 8 <= tb.x;
                let horiz_separated_rl = tb.x + tb.w + 8 <= fb.x;
                if horiz_separated_lr || horiz_separated_rl {
                    // Sibling sub-frames side-by-side inside the same parent boundary:
                    // if clearly vertically stacked with no obstacle between them, drop
                    // cleanly down/up; otherwise route across the inter-subframe gap.
                    let sx = src_port_x.get(&idx).copied().unwrap_or(f_cx);
                    if tb.y >= fb.y + fb.h + 16
                        && !vertical_corridor_blocked(
                            input,
                            &r.from_id,
                            &r.to_id,
                            sx.min(t_cx),
                            sx.max(t_cx),
                            fb.y + fb.h,
                            tb.y,
                        )
                    {
                        let mid_y = (fb.y + fb.h + tb.y) / 2;
                        vec![(sx, fb.y + fb.h), (sx, mid_y), (t_cx, mid_y), (t_cx, tb.y)]
                    } else if fb.y >= tb.y + tb.h + 16
                        && !vertical_corridor_blocked(
                            input,
                            &r.from_id,
                            &r.to_id,
                            f_cx.min(t_cx),
                            f_cx.max(t_cx),
                            tb.y + tb.h,
                            fb.y,
                        )
                    {
                        let mid_y = (tb.y + tb.h + fb.y) / 2;
                        vec![
                            (f_cx, fb.y),
                            (f_cx, mid_y),
                            (t_cx, mid_y),
                            (t_cx, tb.y + tb.h),
                        ]
                    } else if horiz_separated_lr {
                        let gap_x = (fb.x + fb.w + tb.x) / 2;
                        if (f_cy - t_cy).abs() <= 2 {
                            vec![(fb.x + fb.w, f_cy), (tb.x, t_cy)]
                        } else {
                            vec![
                                (fb.x + fb.w, f_cy),
                                (gap_x, f_cy),
                                (gap_x, t_cy),
                                (tb.x, t_cy),
                            ]
                        }
                    } else {
                        let gap_x = (tb.x + tb.w + fb.x) / 2;
                        if (f_cy - t_cy).abs() <= 2 {
                            vec![(fb.x, f_cy), (tb.x + tb.w, t_cy)]
                        } else {
                            vec![
                                (fb.x, f_cy),
                                (gap_x, f_cy),
                                (gap_x, t_cy),
                                (tb.x + tb.w, t_cy),
                            ]
                        }
                    }
                } else {
                    let fr = input.node_row.get(&r.from_id).copied().unwrap_or(0);
                    let tr = input.node_row.get(&r.to_id).copied().unwrap_or(0);
                    let blocked_down = tb.y >= fb.y + fb.h
                        && vertical_corridor_blocked(
                            input,
                            &r.from_id,
                            &r.to_id,
                            f_cx.min(t_cx),
                            f_cx.max(t_cx),
                            fb.y + fb.h,
                            tb.y,
                        );
                    let blocked_up = fb.y >= tb.y + tb.h
                        && vertical_corridor_blocked(
                            input,
                            &r.from_id,
                            &r.to_id,
                            f_cx.min(t_cx),
                            f_cx.max(t_cx),
                            tb.y + tb.h,
                            fb.y,
                        );
                    if tb.y >= fb.y + fb.h && (!blocked_down || tr == fr + 1) {
                        // Direct downward vertical edge (adjacent rows or unobstructed child -> parent direct member).
                        let sx = src_port_x.get(&idx).copied().unwrap_or(f_cx);
                        if sx == t_cx {
                            vec![(sx, fb.y + fb.h), (t_cx, tb.y)]
                        } else {
                            let is_fanned = down_fan_by_src
                                .get(&r.from_id)
                                .is_some_and(|v| v.len() >= 2);
                            let gap_h = tb.y - (fb.y + fb.h);
                            let mid_y = if is_fanned && gap_h >= 60 {
                                fb.y + fb.h + (gap_h / 3).max(20)
                            } else {
                                (fb.y + fb.h + tb.y) / 2
                            };
                            vec![(sx, fb.y + fb.h), (sx, mid_y), (t_cx, mid_y), (t_cx, tb.y)]
                        }
                    } else if fb.y >= tb.y + tb.h && (!blocked_up || fr == tr + 1) {
                        // Direct upward vertical edge.
                        if f_cx == t_cx {
                            vec![(f_cx, fb.y), (t_cx, tb.y + tb.h)]
                        } else {
                            let mid_y = (tb.y + tb.h + fb.y) / 2;
                            vec![
                                (f_cx, fb.y),
                                (f_cx, mid_y),
                                (t_cx, mid_y),
                                (t_cx, tb.y + tb.h),
                            ]
                        }
                    } else if blocked_down || blocked_up || (fr as i32 - tr as i32).abs() > 1 {
                        // Non-adjacent rows in same column: route cleanly around
                        // intermediate ovals via an interior side bypass.
                        let meta = input.columns.get(c1);
                        let use_right = meta.is_some_and(|m| m.comb_side == CombSide::Left);
                        let bx = if use_right {
                            fb.x.max(tb.x) + fb.w.max(tb.w) + 14 + bypass_count * 10
                        } else {
                            fb.x.min(tb.x) - 14 - bypass_count * 10
                        };
                        bypass_count += 1;
                        if use_right {
                            vec![
                                (fb.x + fb.w, f_cy),
                                (bx, f_cy),
                                (bx, t_cy),
                                (tb.x + tb.w, t_cy),
                            ]
                        } else {
                            vec![(fb.x, f_cy), (bx, f_cy), (bx, t_cy), (tb.x, t_cy)]
                        }
                    } else if f_cx < t_cx {
                        vec![(fb.x + fb.w, f_cy), (tb.x, t_cy)]
                    } else {
                        vec![(fb.x, f_cy), (tb.x + tb.w, t_cy)]
                    }
                }
            }
            // Adjacent or multi-column cross-boundary relation.
            (Some(c1), Some(c2))
                if input.columns.get(c1).and_then(|m| m.frame_rect).is_some()
                    || input.columns.get(c2).and_then(|m| m.frame_rect).is_some() =>
            {
                let lo = c1.min(c2);
                let hi = c1.max(c2);
                if hi == lo + 1 {
                    // Adjacent columns: route cleanly across the inter-frame gap!
                    let track = *gap_tracks_used.get(&(lo, hi)).unwrap_or(&0);
                    *gap_tracks_used.entry((lo, hi)).or_insert(0) += 1;
                    let base_gap_x = input
                        .inter_col_gap_x
                        .get(&(lo, hi))
                        .copied()
                        .unwrap_or((f_cx + t_cx) / 2);
                    let offset = if track == 0 {
                        0
                    } else {
                        let mag = track.div_ceil(2) as i32 * CROSS_GAP_TRACK_STEP;
                        if track % 2 == 1 {
                            mag
                        } else {
                            -mag
                        }
                    };
                    let gap_x = base_gap_x + offset;
                    let (start_pt, end_pt) = if c1 < c2 {
                        ((fb.x + fb.w, f_cy), (tb.x, t_cy))
                    } else {
                        ((fb.x, f_cy), (tb.x + tb.w, t_cy))
                    };
                    let ch_id = format!("usecase:gap-{lo}-{hi}");
                    let entry = cross_channel_edges.entry(ch_id).or_insert_with(|| {
                        (
                            Rect::new(
                                (gap_x - 20) as f64,
                                f_cy.min(t_cy) as f64,
                                40.0,
                                ((f_cy - t_cy).abs().max(20)) as f64,
                            ),
                            Vec::new(),
                        )
                    });
                    entry.1.push(gl_edge.id.clone());

                    if (f_cy - t_cy).abs() <= 2 {
                        vec![start_pt, end_pt]
                    } else {
                        vec![start_pt, (gap_x, f_cy), (gap_x, t_cy), end_pt]
                    }
                } else {
                    // Non-adjacent boundaries (jumps over intermediate frames):
                    // route cleanly underneath the intermediate frames using the
                    // adjacent inter-frame gaps whenever `from` or `to` is not
                    // the bottom-most node in its column so we never pierce lower
                    // ovals in the source/target columns.
                    let under_y = input.below_frames_y + 18 + bypass_count * 14;
                    bypass_count += 1;
                    let from_is_bottom = input
                        .columns
                        .get(c1)
                        .and_then(|m| m.node_order.last())
                        .is_some_and(|last| last == &r.from_id);
                    let to_is_bottom = input
                        .columns
                        .get(c2)
                        .and_then(|m| m.node_order.last())
                        .is_some_and(|last| last == &r.to_id);
                    let mut under_pts: Vec<(i32, i32)> = Vec::new();
                    if from_is_bottom {
                        under_pts.push((f_cx, fb.y + fb.h));
                        under_pts.push((f_cx, under_y));
                    } else if c1 < c2 {
                        let gx = input
                            .inter_col_gap_x
                            .get(&(c1, c1 + 1))
                            .copied()
                            .unwrap_or(fb.x + fb.w + 28);
                        under_pts.push((fb.x + fb.w, f_cy));
                        under_pts.push((gx, f_cy));
                        under_pts.push((gx, under_y));
                    } else {
                        let gx = input
                            .inter_col_gap_x
                            .get(&(c1 - 1, c1))
                            .copied()
                            .unwrap_or(fb.x - 28);
                        under_pts.push((fb.x, f_cy));
                        under_pts.push((gx, f_cy));
                        under_pts.push((gx, under_y));
                    }
                    if to_is_bottom {
                        under_pts.push((t_cx, under_y));
                        under_pts.push((t_cx, tb.y + tb.h));
                    } else if c1 < c2 {
                        let gx = input
                            .inter_col_gap_x
                            .get(&(c2 - 1, c2))
                            .copied()
                            .unwrap_or(tb.x - 28);
                        under_pts.push((gx, under_y));
                        under_pts.push((gx, t_cy));
                        under_pts.push((tb.x, t_cy));
                    } else {
                        let gx = input
                            .inter_col_gap_x
                            .get(&(c2, c2 + 1))
                            .copied()
                            .unwrap_or(tb.x + tb.w + 28);
                        under_pts.push((gx, under_y));
                        under_pts.push((gx, t_cy));
                        under_pts.push((tb.x + tb.w, t_cy));
                    }
                    let sx = under_pts.first().map_or(f_cx, |p| p.0);
                    let tx = under_pts.last().map_or(t_cx, |p| p.0);
                    let ch_id = format!("usecase:under-{lo}-{hi}");
                    let entry = cross_channel_edges.entry(ch_id).or_insert_with(|| {
                        (
                            Rect::new(
                                sx.min(tx) as f64,
                                (under_y - 8) as f64,
                                ((sx - tx).abs().max(20)) as f64,
                                16.0,
                            ),
                            Vec::new(),
                        )
                    });
                    entry.1.push(gl_edge.id.clone());
                    under_pts
                }
            }
            // Free-standing (no frames) multi-rank / multi-column edges (e.g. 03_extends_includes).
            _ => {
                if tb.y >= fb.y + fb.h {
                    let sx = src_port_x.get(&idx).copied().unwrap_or(f_cx);
                    let is_fanned = down_fan_by_src
                        .get(&r.from_id)
                        .is_some_and(|v| v.len() >= 2);
                    // When fanning multiple downward branches, bend side arms in
                    // the upper third of the inter-rank gap so a centered label on
                    // any straight middle vertical branch clears the side elbows.
                    let gap_h = tb.y - (fb.y + fb.h);
                    let mid_y = if is_fanned && gap_h >= 60 {
                        fb.y + fb.h + (gap_h / 3).max(20)
                    } else {
                        (fb.y + fb.h + tb.y) / 2
                    };
                    if sx == t_cx {
                        vec![(sx, fb.y + fb.h), (t_cx, tb.y)]
                    } else {
                        vec![(sx, fb.y + fb.h), (sx, mid_y), (t_cx, mid_y), (t_cx, tb.y)]
                    }
                } else if fb.y >= tb.y + tb.h {
                    let mid_y = (tb.y + tb.h + fb.y) / 2;
                    if f_cx == t_cx {
                        vec![(f_cx, fb.y), (t_cx, tb.y + tb.h)]
                    } else {
                        vec![
                            (f_cx, fb.y),
                            (f_cx, mid_y),
                            (t_cx, mid_y),
                            (t_cx, tb.y + tb.h),
                        ]
                    }
                } else if f_cx < t_cx {
                    let mid_x = (fb.x + fb.w + tb.x) / 2;
                    if (f_cy - t_cy).abs() <= 2 {
                        vec![(fb.x + fb.w, f_cy), (tb.x, t_cy)]
                    } else {
                        vec![
                            (fb.x + fb.w, f_cy),
                            (mid_x, f_cy),
                            (mid_x, t_cy),
                            (tb.x, t_cy),
                        ]
                    }
                } else {
                    let mid_x = (tb.x + tb.w + fb.x) / 2;
                    if (f_cy - t_cy).abs() <= 2 {
                        vec![(fb.x, f_cy), (tb.x + tb.w, t_cy)]
                    } else {
                        vec![
                            (fb.x, f_cy),
                            (mid_x, f_cy),
                            (mid_x, t_cy),
                            (tb.x + tb.w, t_cy),
                        ]
                    }
                }
            }
        };

        let pts = dedup_collinear_pts(pts);
        edge_paths.insert(gl_edge.id.clone(), to_f64_pts(&pts));
    }

    for (ch_id, (bounds, owners)) in cross_channel_edges {
        let mut ch = RouteChannel::new(ch_id, bounds);
        ch.owner_edge_ids = owners;
        ch.spacing = CROSS_GAP_TRACK_STEP as f64;
        route_channels.insert(ch.id.clone(), ch);
    }
}

/// Returns `true` when any distinct node box (other than `from_id`/`to_id`) sits
/// inside the vertical corridor `[y_top, y_bot]` overlapping horizontally with
/// `[x_lo, x_hi]`.
fn vertical_corridor_blocked(
    input: &UsecaseRouteInput<'_>,
    from_id: &str,
    to_id: &str,
    x_lo: i32,
    x_hi: i32,
    y_top: i32,
    y_bot: i32,
) -> bool {
    let from_box = input.node_boxes.get(from_id);
    let to_box = input.node_boxes.get(to_id);
    input.node_boxes.values().any(|nb| {
        if from_box.is_some_and(|fb| fb.x == nb.x && fb.y == nb.y && fb.w == nb.w && fb.h == nb.h)
            || to_box.is_some_and(|tb| tb.x == nb.x && tb.y == nb.y && tb.w == nb.w && tb.h == nb.h)
        {
            return false;
        }
        let horiz_hit = nb.x <= x_hi + 2 && nb.x + nb.w >= x_lo - 2;
        let vert_hit = nb.y < y_bot - 2 && nb.y + nb.h > y_top + 2;
        horiz_hit && vert_hit
    })
}
