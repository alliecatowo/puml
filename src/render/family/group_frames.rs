use crate::model::FamilyGroup;
use crate::render::graph_layout::GroupTabSpec;
use crate::render::svg::escape_text;

use super::class_types::ClassNodeBox;

#[derive(Debug, Clone, Copy)]
pub(super) struct ClassGroupFrameRect {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: i32,
    pub(super) h: i32,
    /// Height of the visual header band (tab + label gap) that edges must not
    /// route through.  Equal to `CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP + depth_outset`.
    /// Used by `snap_path_to_frame_boundaries` to push horizontal routing segments
    /// below the header (#1446).
    pub(super) label_header: i32,
    /// Canonical width of the opaque package/rectangle header tab, or `None`
    /// for frameless/non-tab groups (e.g. `namespace`, `together`).
    #[allow(dead_code)]
    pub(super) tab_w: Option<i32>,
}

pub(super) const CLASS_GROUP_DEPTH_OUTSET: i32 = 18;
pub(super) const CLASS_GROUP_BASE_PAD: i32 = 20;
pub(super) const CLASS_GROUP_TAB_HEIGHT: i32 = 24;
pub(super) const CLASS_GROUP_LABEL_GAP: i32 = 28;

/// Canonical pixel width of a package/rectangle header tab given its display
/// label length and enclosing frame width.
pub(super) fn class_group_tab_width(label_len: usize, frame_w: i32) -> i32 {
    ((label_len as i32) * 8 + 16).max(60).min(frame_w)
}

/// Build graph-layout tab specs for every tab-bearing group frame so the
/// orthogonal router computes identical tab rectangles to `render_class_group_frames`.
pub(super) fn build_group_tab_specs(
    group_frames: &[RenderGroupFrame],
    resolve_id: impl Fn(&str) -> String,
) -> Vec<GroupTabSpec> {
    let max_depth = group_frames.iter().map(|f| f.depth).max().unwrap_or(0);
    group_frames
        .iter()
        .filter(|g| matches!(g.kind.as_str(), "rectangle" | "package"))
        .map(|g| GroupTabSpec {
            scope: g.scope.clone(),
            member_ids: g.member_ids.iter().map(|m| resolve_id(m)).collect(),
            depth: g.depth,
            max_depth,
            label_len: g.display_label().len(),
            base_pad: CLASS_GROUP_BASE_PAD,
            depth_outset: CLASS_GROUP_DEPTH_OUTSET,
            tab_height: CLASS_GROUP_TAB_HEIGHT,
            label_gap: CLASS_GROUP_LABEL_GAP,
        })
        .collect()
}

pub(super) fn class_group_frame_rect(
    group: &RenderGroupFrame,
    max_group_depth: usize,
    node_boxes: &std::collections::BTreeMap<String, ClassNodeBox>,
) -> Option<ClassGroupFrameRect> {
    class_group_frame_rect_min_header(group, max_group_depth, node_boxes, false)
}

pub(super) fn class_group_frame_rect_min_header(
    group: &RenderGroupFrame,
    max_group_depth: usize,
    node_boxes: &std::collections::BTreeMap<String, ClassNodeBox>,
    enforce_header_min_width: bool,
) -> Option<ClassGroupFrameRect> {
    let mut gx_min = i32::MAX;
    let mut gy_min = i32::MAX;
    let mut gx_max = i32::MIN;
    let mut gy_max = i32::MIN;
    let mut found_any = false;
    for member_id in &group.member_ids {
        if let Some(bx) = node_boxes.get(member_id.as_str()) {
            gx_min = gx_min.min(bx.x);
            gy_min = gy_min.min(bx.y);
            gx_max = gx_max.max(bx.x + bx.w);
            gy_max = gy_max.max(bx.y + bx.h);
            found_any = true;
        }
    }
    if !found_any {
        return None;
    }

    let depth_outset =
        (max_group_depth.saturating_sub(group.depth) as i32) * CLASS_GROUP_DEPTH_OUTSET;
    let pad = CLASS_GROUP_BASE_PAD + depth_outset;
    let label_header = CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP + depth_outset;
    let raw_w = (gx_max - gx_min) + pad * 2;
    let w = if enforce_header_min_width {
        let min_header_w = ((group.display_label().chars().count() as i32) * 8 + 32).max(80);
        raw_w.max(min_header_w)
    } else {
        raw_w
    };
    let x = gx_min - pad - (w - raw_w) / 2;
    let y = gy_min - pad - label_header;
    let h = (gy_max - gy_min) + pad * 2 + label_header;

    let tab_w = matches!(group.kind.as_str(), "rectangle" | "package")
        .then(|| class_group_tab_width(group.display_label().len(), w));

    Some(ClassGroupFrameRect {
        x,
        y,
        w,
        h,
        label_header,
        tab_w,
    })
}

/// Compute rendered rectangles for all `group_frames`.
///
/// When `enforce_header_min_width` is `false` (class/object/C4), each group's
/// rectangle is computed directly from its member `node_boxes` (preserving
/// existing layouts byte-identically).
///
/// When `enforce_header_min_width` is `true` (usecase boundaries), rectangles
/// are computed bottom-up from deepest nesting depth to depth 0 so every parent
/// frame strictly encloses all of its child sub-frames (even when a child frame
/// expands horizontally to fit a long header title) with comfortable padding.
pub(super) fn compute_group_frame_rects(
    group_frames: &[RenderGroupFrame],
    max_group_depth: usize,
    node_boxes: &std::collections::BTreeMap<String, ClassNodeBox>,
    enforce_header_min_width: bool,
) -> std::collections::BTreeMap<String, ClassGroupFrameRect> {
    let mut rects: std::collections::BTreeMap<String, ClassGroupFrameRect> =
        std::collections::BTreeMap::new();
    if !enforce_header_min_width {
        for group in group_frames {
            if let Some(rect) =
                class_group_frame_rect_min_header(group, max_group_depth, node_boxes, false)
            {
                rects.insert(group.scope.clone(), rect);
            }
        }
        return rects;
    }

    // Process deepest nested frames first so parent frames can expand around
    // their actual child frame rects (including long child header tabs).
    let mut order: Vec<&RenderGroupFrame> = group_frames.iter().collect();
    order.sort_by(|a, b| {
        b.depth
            .cmp(&a.depth)
            .then_with(|| a.scope.as_str().cmp(b.scope.as_str()))
    });

    for group in order {
        let Some(mut rect) =
            class_group_frame_rect_min_header(group, max_group_depth, node_boxes, true)
        else {
            continue;
        };
        let mut x0 = rect.x;
        let mut y0 = rect.y;
        let mut x1 = rect.x + rect.w;
        let mut y1 = rect.y + rect.h;

        let prefix = format!("{}::", group.scope);
        for child in group_frames {
            if child.depth != group.depth + 1 {
                continue;
            }
            let Some(rest) = child.scope.strip_prefix(&prefix) else {
                continue;
            };
            if rest.contains("::") {
                continue;
            }
            if let Some(ch_rect) = rects.get(&child.scope) {
                x0 = x0.min(ch_rect.x - CLASS_GROUP_DEPTH_OUTSET);
                x1 = x1.max(ch_rect.x + ch_rect.w + CLASS_GROUP_DEPTH_OUTSET);
                y0 = y0.min(ch_rect.y - CLASS_GROUP_TAB_HEIGHT - 12);
                y1 = y1.max(ch_rect.y + ch_rect.h + CLASS_GROUP_DEPTH_OUTSET);
            }
        }

        let min_header_w = ((group.display_label().chars().count() as i32) * 8 + 32).max(80);
        let cur_w = x1 - x0;
        if cur_w < min_header_w {
            let extra = min_header_w - cur_w;
            x0 -= extra / 2;
            x1 = x0 + min_header_w;
        }
        rect.x = x0;
        rect.y = y0;
        rect.w = x1 - x0;
        rect.h = y1 - y0;
        rects.insert(group.scope.clone(), rect);
    }

    rects
}

/// Render the group/package/namespace frames for a class diagram.
///
/// Draws labeled frame rectangles (with optional tab headers) behind all node
/// boxes so that node rectangles visually sit on top of the frame borders.
pub(super) fn render_class_group_frames(
    out: &mut String,
    group_frames: &[RenderGroupFrame],
    max_group_depth: usize,
    node_boxes: &std::collections::BTreeMap<String, ClassNodeBox>,
    enforce_header_min_width: bool,
) {
    let rects = compute_group_frame_rects(
        group_frames,
        max_group_depth,
        node_boxes,
        enforce_header_min_width,
    );
    for group in group_frames {
        let Some(&rect) = rects.get(&group.scope) else {
            continue;
        };
        let fx = rect.x;
        let fy = rect.y;
        let fw = rect.w;
        let fh = rect.h;

        let group_label = group.display_label();
        let frame_fill = group
            .fill_color
            .as_deref()
            .and_then(|c| {
                let token = c.trim_start_matches('#');
                crate::theme::color::parse_color_value(token)
                    .or_else(|| crate::theme::color::parse_color_value(c))
            })
            .unwrap_or_else(|| "none".to_string());

        out.push_str(&format!(
            "<rect class=\"uml-group-frame\" data-uml-group=\"{}\" x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"6\" ry=\"6\" fill=\"{frame_fill}\" stroke=\"#6366f1\" stroke-width=\"1.5\" stroke-dasharray=\"5 3\"/>",
            escape_text(&group.scope)
        ));
        if let Some(tab_w) = rect.tab_w {
            let tab_h = CLASS_GROUP_TAB_HEIGHT;
            out.push_str(&format!(
                "<rect x=\"{fx}\" y=\"{fy}\" width=\"{tab_w}\" height=\"{tab_h}\" rx=\"6\" ry=\"6\" fill=\"#ffffff\" stroke=\"#6366f1\" stroke-width=\"1.5\"/>"
            ));
            out.push_str(&format!(
                "<rect x=\"{fx}\" y=\"{}\" width=\"{tab_w}\" height=\"8\" fill=\"#ffffff\" stroke=\"none\"/>",
                fy + tab_h - 8
            ));
            out.push_str(&format!(
                "<text x=\"{tx}\" y=\"{ty}\" font-family=\"monospace\" font-size=\"11\" font-weight=\"600\" fill=\"#4338ca\">{label}</text>",
                tx = fx + 8,
                ty = fy + 16,
                label = escape_text(&group_label)
            ));
            out.push_str(&format!(
                "<line x1=\"{fx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"#6366f1\" stroke-width=\"1\"/>",
                fy + tab_h,
                fx + fw,
                fy + tab_h
            ));
        } else {
            out.push_str(&format!(
                "<text x=\"{tx}\" y=\"{ty}\" font-family=\"monospace\" font-size=\"11\" font-weight=\"600\" fill=\"#4338ca\">{label}</text>",
                tx = fx + 8,
                ty = fy + 14,
                label = escape_text(&group_label)
            ));
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct RenderGroupFrame {
    pub(super) kind: String,
    pub(super) label: Option<String>,
    pub(super) scope: String,
    pub(super) member_ids: Vec<String>,
    pub(super) depth: usize,
    pub(super) fill_color: Option<String>,
}

impl RenderGroupFrame {
    pub(super) fn display_label(&self) -> String {
        match self.label.as_deref() {
            Some(label) if !label.is_empty() => {
                // For boundary keywords like `rectangle` (used in usecase diagrams as
                // system-boundary frames, fix #553), the label alone is the display
                // name — the keyword is structural, not part of the visible text.
                if self.kind == "rectangle" {
                    label.to_string()
                } else {
                    format!("{} {}", self.kind, label)
                }
            }
            _ => self.kind.clone(),
        }
    }
}

pub(super) fn collect_render_group_frames(groups: &[FamilyGroup]) -> Vec<RenderGroupFrame> {
    let mut frames: std::collections::BTreeMap<String, RenderGroupFrame> =
        std::collections::BTreeMap::new();

    // Pass 1: register all explicit `FamilyGroup` declarations first (keyed by
    // full scope) so nested `rectangle` / colored blocks preserve their exact
    // `kind`, short display `label`, and inline `fill_color`.
    for group in groups {
        let explicit_scope = group
            .label
            .as_deref()
            .filter(|label| !label.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| group.kind.clone());
        if group.member_ids.is_empty() {
            continue;
        }
        let parts: Vec<&str> = explicit_scope
            .split("::")
            .filter(|part| !part.is_empty())
            .collect();
        let depth = parts.len().saturating_sub(1);
        let leaf_label = if group.label.as_deref().is_some_and(|l| !l.is_empty()) {
            parts.last().map(|s| (*s).to_string())
        } else {
            None
        };
        let entry = frames
            .entry(explicit_scope.clone())
            .or_insert_with(|| RenderGroupFrame {
                kind: group.kind.clone(),
                label: leaf_label,
                scope: explicit_scope.clone(),
                member_ids: Vec::new(),
                depth,
                fill_color: group.fill_color.clone(),
            });
        if entry.fill_color.is_none() && group.fill_color.is_some() {
            entry.fill_color = group.fill_color.clone();
        }
        entry.member_ids.extend(group.member_ids.iter().cloned());
    }

    // Pass 2: synthesize any intermediate ancestor frames implied by `::`-scoped
    // member IDs without overwriting explicit nested group metadata from Pass 1.
    for group in groups {
        for member_id in &group.member_ids {
            let node_id = member_id
                .split('\t')
                .next()
                .unwrap_or(member_id.as_str())
                .trim();
            if node_id.is_empty() {
                continue;
            }
            let parts = node_id
                .split("::")
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>();
            if parts.len() < 2 {
                continue;
            }
            for prefix_len in 1..parts.len() {
                let scope = parts[..prefix_len].join("::");
                let label = parts.get(prefix_len - 1).map(|value| (*value).to_string());
                let entry = frames
                    .entry(scope.clone())
                    .or_insert_with(|| RenderGroupFrame {
                        kind: group.kind.clone(),
                        label,
                        scope: scope.clone(),
                        member_ids: Vec::new(),
                        depth: prefix_len.saturating_sub(1),
                        fill_color: None,
                    });
                entry.member_ids.push(node_id.to_string());
            }
        }
    }

    let mut frames = frames.into_values().collect::<Vec<_>>();
    for frame in &mut frames {
        frame.member_ids.sort();
        frame.member_ids.dedup();
    }
    frames.sort_by(|a, b| {
        (a.depth, a.scope.as_str(), a.kind.as_str()).cmp(&(
            b.depth,
            b.scope.as_str(),
            b.kind.as_str(),
        ))
    });
    frames
}
