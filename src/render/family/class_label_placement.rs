//! Port-aware multiplicity/role placement and non-bisected edge label placement
//! for class diagrams (`DiagramKind::Class`).
//!
//! Runs as Pass 2 after all class relation polylines and markers are finalized,
//! so every label and endpoint annotation avoids node boxes, arrowheads,
//! triangles, diamonds, all edge segments, package header tabs/borders, and
//! previously placed text.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{FamilyRelation, FamilyRelationEndpointMarker};
use crate::render::svg::escape_text;

use super::class_relation_labels::relation_label_svg;
use super::class_types::{ClassEndpointAnchor, ClassNodeBox, ClassPortSide};
use super::group_frames::{ClassGroupFrameRect, CLASS_GROUP_TAB_HEIGHT};

/// Integer axis-aligned rectangle used for text/marker/node collision scoring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TextRect {
    pub(super) x1: i32,
    pub(super) y1: i32,
    pub(super) x2: i32,
    pub(super) y2: i32,
}

impl TextRect {
    pub(super) const fn new(x1: i32, y1: i32, x2: i32, y2: i32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    pub(super) const fn expanded(self, pad: i32) -> Self {
        Self::new(self.x1 - pad, self.y1 - pad, self.x2 + pad, self.y2 + pad)
    }

    pub(super) fn overlaps(self, other: Self) -> bool {
        self.x1 < other.x2 && self.x2 > other.x1 && self.y1 < other.y2 && self.y2 > other.y1
    }

    pub(super) fn overlap_area(self, other: Self) -> i64 {
        let ox = (self.x2.min(other.x2) - self.x1.max(other.x1)).max(0) as i64;
        let oy = (self.y2.min(other.y2) - self.y1.max(other.y1)).max(0) as i64;
        ox * oy
    }
}

/// One rendered straight segment of a class relation polyline.
#[derive(Clone, Copy, Debug)]
pub(super) struct EdgeSegment {
    pub(super) ax: i32,
    pub(super) ay: i32,
    pub(super) bx: i32,
    pub(super) by: i32,
}

impl EdgeSegment {
    const fn new(ax: i32, ay: i32, bx: i32, by: i32) -> Self {
        Self { ax, ay, bx, by }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextAnchor {
    Start,
    Middle,
    End,
}

impl TextAnchor {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Middle => "middle",
            Self::End => "end",
        }
    }
}

/// Metadata captured during Pass 1 (edge emission) for Pass 2 (label placement).
pub(super) struct PendingClassRelationLabels<'a> {
    pub(super) relation: &'a FamilyRelation,
    pub(super) from_box: ClassNodeBox,
    pub(super) to_box: ClassNodeBox,
    pub(super) from_anchor: ClassEndpointAnchor,
    pub(super) to_anchor: ClassEndpointAnchor,
    pub(super) has_start_marker: bool,
    pub(super) has_end_marker: bool,
    pub(super) has_start_diamond: bool,
    pub(super) has_end_diamond: bool,
    pub(super) polyline: Vec<(i32, i32)>,
    pub(super) usecase_dependency: Option<&'a str>,
    pub(super) label_color: String,
}

impl PendingClassRelationLabels<'_> {
    fn endpoint_spec(&self, is_from: bool, is_role: bool) -> EndpointSpec {
        if is_from {
            EndpointSpec {
                owner: self.from_box,
                anchor: self.from_anchor,
                has_marker: self.has_start_marker,
                has_diamond: self.has_start_diamond,
                is_role,
            }
        } else {
            EndpointSpec {
                owner: self.to_box,
                anchor: self.to_anchor,
                has_marker: self.has_end_marker,
                has_diamond: self.has_end_diamond,
                is_role,
            }
        }
    }
}

/// Shared immutable canvas and obstacle inputs for Pass 2 class label layout.
pub(super) struct ClassLabelPassInput<'a> {
    pub(super) all_segments: &'a [EdgeSegment],
    pub(super) marker_rects: &'a [TextRect],
    pub(super) node_boxes: &'a BTreeMap<String, ClassNodeBox>,
    pub(super) group_frame_rects: &'a [ClassGroupFrameRect],
    pub(super) svg_width: i32,
    pub(super) svg_height: i32,
    pub(super) canvas_top: i32,
    pub(super) member_color: &'a str,
}

#[derive(Clone, Copy)]
struct EndpointSpec {
    owner: ClassNodeBox,
    anchor: ClassEndpointAnchor,
    has_marker: bool,
    has_diamond: bool,
    is_role: bool,
}

/// Compute the visual exclusion bounding box of an arrowhead, triangle, or
/// diamond marker attached at `anchor`.
pub(super) fn marker_exclusion_rect(
    anchor: ClassEndpointAnchor,
    marker: Option<FamilyRelationEndpointMarker>,
) -> Option<TextRect> {
    let m = marker?;
    let (ax, ay) = (anchor.x, anchor.y);
    if matches!(
        m,
        FamilyRelationEndpointMarker::DiamondFilled | FamilyRelationEndpointMarker::DiamondOpen
    ) {
        return Some(match anchor.side {
            ClassPortSide::Bottom => TextRect::new(ax - 7, ay - 14, ax + 7, ay + 15),
            ClassPortSide::Top => TextRect::new(ax - 7, ay - 15, ax + 7, ay + 14),
            ClassPortSide::Right => TextRect::new(ax - 14, ay - 7, ax + 15, ay + 7),
            ClassPortSide::Left => TextRect::new(ax - 15, ay - 7, ax + 14, ay + 7),
        });
    }
    let (depth, half_w) = if matches!(m, FamilyRelationEndpointMarker::Triangle) {
        (16, 9)
    } else {
        (12, 7)
    };
    Some(match anchor.side {
        ClassPortSide::Bottom => TextRect::new(ax - half_w, ay, ax + half_w, ay + depth),
        ClassPortSide::Top => TextRect::new(ax - half_w, ay - depth, ax + half_w, ay),
        ClassPortSide::Right => TextRect::new(ax, ay - half_w, ax + depth, ay + half_w),
        ClassPortSide::Left => TextRect::new(ax - depth, ay - half_w, ax, ay + half_w),
    })
}

/// Conservative bounding box of a single- or multi-line monospace `<text>`.
fn text_rect_for(x: i32, y: i32, anchor: TextAnchor, text: &str, font_size: i32) -> TextRect {
    let char_w = if font_size <= 10 { 6 } else { 7 };
    let max_chars = text
        .split('\n')
        .map(|l| l.chars().count() as i32)
        .max()
        .unwrap_or(1)
        .max(1);
    let line_count = text.split('\n').count().max(1) as i32;
    let width = max_chars * char_w;
    let (x1, x2) = match anchor {
        TextAnchor::Start => (x, x + width),
        TextAnchor::Middle => {
            let half = (width + 1) / 2;
            (x - half, x + half)
        }
        TextAnchor::End => (x - width, x),
    };
    let ascent = (font_size * 9 + 5) / 10;
    let descent = (font_size + 3) / 4;
    if line_count <= 1 {
        TextRect::new(x1, y - ascent, x2, y + descent)
    } else {
        let total_h = (line_count - 1) * (font_size + 2);
        let start_y = y - total_h / 2;
        TextRect::new(x1, start_y - ascent, x2, start_y + total_h + descent)
    }
}

/// Exact segment-vs-rectangle intersection check (orthogonal and diagonal).
fn segment_intersects_rect(seg: EdgeSegment, r: TextRect) -> bool {
    if seg.ax.max(seg.bx) < r.x1
        || seg.ax.min(seg.bx) > r.x2
        || seg.ay.max(seg.by) < r.y1
        || seg.ay.min(seg.by) > r.y2
    {
        return false;
    }
    if seg.ax == seg.bx || seg.ay == seg.by {
        return true;
    }
    let (dx, dy) = ((seg.bx - seg.ax) as f64, (seg.by - seg.ay) as f64);
    let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
    for (p, q) in [
        (-dx, (seg.ax - r.x1) as f64),
        (dx, (r.x2 - seg.ax) as f64),
        (-dy, (seg.ay - r.y1) as f64),
        (dy, (r.y2 - seg.ay) as f64),
    ] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                return false;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 > t1 {
                return false;
            }
        }
    }
    t0 <= t1
}

struct PlacementEnv<'a> {
    node_rects: Vec<TextRect>,
    all_segments: &'a [EdgeSegment],
    marker_rects: &'a [TextRect],
    group_frame_rects: &'a [ClassGroupFrameRect],
    svg_width: i32,
    svg_height: i32,
    canvas_top: i32,
}

impl PlacementEnv<'_> {
    fn score_rect(&self, rect: TextRect, placed: &[TextRect], pref_penalty: i64) -> i64 {
        let mut score = pref_penalty;
        if rect.x1 < 2
            || rect.x2 > self.svg_width - 2
            || rect.y1 < self.canvas_top
            || rect.y2 > self.svg_height - 2
        {
            score += 100_000;
        } else if rect.x1 < 6 || rect.x2 > self.svg_width - 6 {
            score += 40;
        }
        let node_check = rect.expanded(2);
        for &nb in &self.node_rects {
            if node_check.overlaps(nb) {
                score += 50_000 + node_check.overlap_area(nb) * 4;
            }
        }
        let marker_check = rect.expanded(1);
        for &mr in self.marker_rects {
            if marker_check.overlaps(mr) {
                score += 20_000 + marker_check.overlap_area(mr) * 2;
            }
        }
        let text_check = rect.expanded(2);
        for &pr in placed {
            if text_check.overlaps(pr) {
                score += 15_000 + text_check.overlap_area(pr) * 2;
            }
        }
        let seg_check = rect.expanded(2);
        for &seg in self.all_segments {
            if segment_intersects_rect(seg, seg_check) {
                score += 8_000;
            }
        }
        let frame_check = rect.expanded(1);
        for gf in self.group_frame_rects {
            let tab_band =
                TextRect::new(gf.x, gf.y, gf.x + gf.w, gf.y + CLASS_GROUP_TAB_HEIGHT + 2);
            if frame_check.overlaps(tab_band) {
                score += 6_000 + frame_check.overlap_area(tab_band);
            }
            for border in [
                EdgeSegment::new(gf.x, gf.y, gf.x + gf.w, gf.y),
                EdgeSegment::new(gf.x, gf.y + gf.h, gf.x + gf.w, gf.y + gf.h),
                EdgeSegment::new(gf.x, gf.y, gf.x, gf.y + gf.h),
                EdgeSegment::new(gf.x + gf.w, gf.y, gf.x + gf.w, gf.y + gf.h),
            ] {
                if segment_intersects_rect(border, frame_check) {
                    score += 2_000;
                }
            }
        }
        score
    }
}

fn place_endpoint_annotation(
    env: &PlacementEnv<'_>,
    placed: &[TextRect],
    spec: EndpointSpec,
    text: &str,
) -> (i32, i32, TextAnchor, TextRect) {
    let lat = if spec.has_marker || spec.has_diamond {
        10
    } else {
        7
    };
    let (ax, ay, owner) = (spec.anchor.x, spec.anchor.y, spec.owner);
    let mut candidates: Vec<(i32, i32, TextAnchor)> = Vec::with_capacity(8);

    match spec.anchor.side {
        ClassPortSide::Bottom | ClassPortSide::Top => {
            let (y_near, y_far) = if spec.anchor.side == ClassPortSide::Bottom {
                (owner.y + owner.h + 13, owner.y + owner.h + 24)
            } else {
                (owner.y - 5, owner.y - 17)
            };
            let sides = if spec.is_role {
                [(1, TextAnchor::Start), (-1, TextAnchor::End)]
            } else {
                [(-1, TextAnchor::End), (1, TextAnchor::Start)]
            };
            for (y, off) in [(y_near, lat), (y_far, lat), (y_near, lat + 8)] {
                for (dir, anchor_kind) in sides {
                    candidates.push((ax + dir * off, y, anchor_kind));
                }
            }
        }
        ClassPortSide::Right | ClassPortSide::Left => {
            let gap = if spec.has_diamond {
                16
            } else if spec.has_marker {
                12
            } else {
                6
            };
            let (x_near, step, anchor_kind) = if spec.anchor.side == ClassPortSide::Right {
                (owner.x + owner.w + gap, 12, TextAnchor::Start)
            } else {
                (owner.x - gap, -12, TextAnchor::End)
            };
            let ys = if spec.is_role {
                [ay + 13, ay - 6]
            } else {
                [ay - 6, ay + 13]
            };
            for x in [x_near, x_near + step] {
                for y in ys {
                    candidates.push((x, y, anchor_kind));
                }
            }
        }
    }

    let mut best: Option<(i64, i32, i32, TextAnchor, TextRect)> = None;
    for (idx, (cx, cy, anchor_kind)) in candidates.into_iter().enumerate() {
        let rect = text_rect_for(cx, cy, anchor_kind, text, 10);
        let score = env.score_rect(rect, placed, (idx as i64) * 12);
        if best.is_none_or(|(s, _, _, _, _)| score < s) {
            best = Some((score, cx, cy, anchor_kind, rect));
        }
    }
    match best {
        Some((_, cx, cy, anchor_kind, rect)) => (cx, cy, anchor_kind, rect),
        None => {
            let rect = text_rect_for(ax - lat, ay - 6, TextAnchor::End, text, 10);
            (ax - lat, ay - 6, TextAnchor::End, rect)
        }
    }
}

fn place_edge_label(
    env: &PlacementEnv<'_>,
    placed: &[TextRect],
    polyline: &[(i32, i32)],
    text: &str,
    font_size: i32,
) -> (i32, i32, TextRect) {
    let base_rect = text_rect_for(0, 0, TextAnchor::Middle, text, font_size);
    let half_w = (base_rect.x2 - base_rect.x1 + 1) / 2;

    let mut segs: Vec<(i64, EdgeSegment)> = polyline
        .windows(2)
        .filter_map(|w| {
            let ((ax, ay), (bx, by)) = (w[0], w[1]);
            let len_sq = ((bx - ax) as i64).pow(2) + ((by - ay) as i64).pow(2);
            (len_sq > 0).then_some((len_sq, EdgeSegment { ax, ay, bx, by }))
        })
        .collect();
    segs.sort_by_key(|a| std::cmp::Reverse(a.0));

    let mut candidates: Vec<(i32, i32, i64)> = Vec::new();
    for (seg_rank, (len_sq, seg)) in segs.iter().enumerate() {
        let len = (*len_sq as f64).sqrt() as i32;
        if seg_rank > 0 && len < 16 {
            continue;
        }
        let seg_bonus = (seg_rank as i64) * 60;

        if seg.ay == seg.by {
            let (x_lo, x_hi, sy) = (seg.ax.min(seg.bx), seg.ax.max(seg.bx), seg.ay);
            let fracs: &[(i32, i32, i64)] = if len >= 50 {
                &[(1, 2, 0), (1, 3, 20), (2, 3, 20), (1, 4, 40), (3, 4, 40)]
            } else {
                &[(1, 2, 0)]
            };
            for &(num, den, fp) in fracs {
                let cx = (x_lo + (x_hi - x_lo) * num / den)
                    .clamp(4 + half_w, env.svg_width - 4 - half_w);
                for (dy, dp) in [(-6, 0), (14, 10), (-12, 25), (20, 35)] {
                    candidates.push((cx, sy + dy, seg_bonus + fp + dp));
                }
            }
        } else if seg.ax == seg.bx {
            let (y_lo, y_hi, sx) = (seg.ay.min(seg.by), seg.ay.max(seg.by), seg.ax);
            let trim = 18.min(len / 4);
            let (span_lo, span_hi) = (y_lo + trim, (y_hi - trim).max(y_lo + trim));
            let fracs: &[(i32, i32, i64)] = if len >= 120 {
                &[
                    (1, 2, 0),
                    (1, 3, 15),
                    (2, 3, 15),
                    (1, 4, 30),
                    (3, 4, 30),
                    (1, 6, 45),
                    (5, 6, 45),
                ]
            } else if len >= 40 {
                &[(1, 2, 0), (1, 3, 15), (2, 3, 15)]
            } else {
                &[(1, 2, 0)]
            };
            for &(num, den, fp) in fracs {
                let baseline_y = span_lo + (span_hi - span_lo) * num / den + 4;
                for (gap, gp) in [(8, 0), (16, 24), (32, 40)] {
                    candidates.push((sx - gap - half_w, baseline_y, seg_bonus + fp + gp));
                    candidates.push((sx + gap + half_w, baseline_y, seg_bonus + fp + gp + 6));
                }
            }
        } else {
            let (dx, dy) = ((seg.bx - seg.ax) as f64, (seg.by - seg.ay) as f64);
            let norm = dx.hypot(dy).max(1.0);
            let off_x = ((-dy / norm) * (10.0 + half_w as f64 * 0.6)) as i32;
            let off_y = ((dx / norm) * 14.0) as i32;
            for &(num, den, fp) in &[(1, 2, 0), (2, 5, 15), (3, 5, 15)] {
                let mx = seg.ax + (seg.bx - seg.ax) * num / den;
                let my = seg.ay + (seg.by - seg.ay) * num / den;
                candidates.push((mx + off_x, my + off_y, seg_bonus + fp));
                candidates.push((mx - off_x, my - off_y, seg_bonus + fp + 8));
            }
        }
    }

    if candidates.is_empty() {
        let (fx, fy) = polyline
            .first()
            .copied()
            .unwrap_or((env.svg_width / 2, env.canvas_top + 20));
        let (lx, ly) = polyline.last().copied().unwrap_or((fx, fy));
        candidates.push(((fx + lx) / 2, (fy + ly) / 2 - 8, 0));
    }

    let mut best: Option<(i64, i32, i32, TextRect)> = None;
    for (cx, cy, pref_pen) in candidates {
        let rect = text_rect_for(cx, cy, TextAnchor::Middle, text, font_size);
        let score = env.score_rect(rect, placed, pref_pen);
        if best.is_none_or(|(s, _, _, _)| score < s) {
            best = Some((score, cx, cy, rect));
        }
    }
    match best {
        Some((_, cx, cy, rect)) => (cx, cy, rect),
        None => {
            let (cx, cy) = (env.svg_width / 2, env.canvas_top + 20);
            (
                cx,
                cy,
                text_rect_for(cx, cy, TextAnchor::Middle, text, font_size),
            )
        }
    }
}

/// Pass 2 for class diagrams: place and emit all endpoint cardinalities, roles,
/// edge labels, and stereotypes with complete visibility of all rendered edges,
/// nodes, markers, and package frames.
pub(super) fn render_class_relation_labels_pass(
    out: &mut String,
    pending: &[PendingClassRelationLabels<'_>],
    input: &ClassLabelPassInput<'_>,
) {
    let member_color = input.member_color;
    let mut unique_nodes: Vec<TextRect> = Vec::new();
    let mut seen_boxes: BTreeSet<(i32, i32, i32, i32)> = BTreeSet::new();
    for nb in input.node_boxes.values() {
        if seen_boxes.insert((nb.x, nb.y, nb.w, nb.h)) {
            unique_nodes.push(TextRect::new(nb.x, nb.y, nb.x + nb.w, nb.y + nb.h));
        }
    }

    let env = PlacementEnv {
        node_rects: unique_nodes,
        all_segments: input.all_segments,
        marker_rects: input.marker_rects,
        group_frame_rects: input.group_frame_rects,
        svg_width: input.svg_width,
        svg_height: input.svg_height,
        canvas_top: input.canvas_top.max(4),
    };
    let mut placed: Vec<TextRect> = Vec::new();

    // Sub-pass 2A: Endpoint multiplicities and roles first (anchored to ports).
    for item in pending {
        let endpoints = [
            (item.relation.left_cardinality.as_deref(), true, false),
            (item.relation.right_cardinality.as_deref(), false, false),
            (item.relation.left_role.as_deref(), true, true),
            (item.relation.right_role.as_deref(), false, true),
        ];
        for (maybe_text, is_from, is_role) in endpoints {
            let Some(text) = maybe_text else {
                continue;
            };
            let spec = item.endpoint_spec(is_from, is_role);
            let (x, y, anchor, rect) = place_endpoint_annotation(&env, &placed, spec, text);
            placed.push(rect);
            out.push_str(&format!(
                "<text x=\"{x}\" y=\"{y}\" text-anchor=\"{}\" font-family=\"monospace\" font-size=\"10\" fill=\"{member_color}\">{}</text>",
                anchor.as_str(),
                escape_text(text),
            ));
        }
    }

    // Sub-pass 2B: Main edge labels and relation stereotypes.
    for item in pending {
        let main_label = item
            .usecase_dependency
            .or(item.relation.label.as_deref())
            .filter(|l| !l.trim().is_empty());

        let mut main_pos: Option<(i32, i32)> = None;
        if let Some(label) = main_label {
            let (lx, ly, rect) = place_edge_label(&env, &placed, &item.polyline, label, 11);
            placed.push(rect);
            main_pos = Some((lx, ly));
            out.push_str(&relation_label_svg(lx, ly, label, 11, &item.label_color));
        }

        if let Some(stereotype) = item.relation.stereotype.as_deref() {
            if item.usecase_dependency.is_none() && !stereotype.trim().is_empty() {
                let display = format!("<<{stereotype}>>");
                let (sx, sy, rect) = if let Some((lx, ly)) = main_pos {
                    let above = text_rect_for(lx, ly - 14, TextAnchor::Middle, &display, 10);
                    let below = text_rect_for(lx, ly + 14, TextAnchor::Middle, &display, 10);
                    let sa = env.score_rect(above, &placed, 0);
                    let sb = env.score_rect(below, &placed, 20);
                    if sa <= sb && sa < 8_000 {
                        (lx, ly - 14, above)
                    } else if sb < 8_000 {
                        (lx, ly + 14, below)
                    } else {
                        place_edge_label(&env, &placed, &item.polyline, &display, 10)
                    }
                } else {
                    place_edge_label(&env, &placed, &item.polyline, &display, 10)
                };
                placed.push(rect);
                out.push_str(&format!(
                    "<text x=\"{sx}\" y=\"{sy}\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"10\" fill=\"{member_color}\">&lt;&lt;{}&gt;&gt;</text>",
                    escape_text(stereotype)
                ));
            }
        }
    }
}
