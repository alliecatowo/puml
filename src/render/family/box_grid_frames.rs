use std::collections::BTreeMap;

use crate::model::{FamilyDocument, FamilyNodeKind};
use crate::render::svg::escape_text;
use crate::theme::ComponentStyle;

use super::box_grid::PackageLayout;
use super::group_frames::collect_render_group_frames;

pub(super) struct BoxGridPackageFrameInputs<'a> {
    pub(super) doc: &'a FamilyDocument,
    pub(super) pkg_layouts: &'a [PackageLayout],
    pub(super) pkg_frame_widths: &'a [i32],
    pub(super) pkg_frame_heights: &'a [i32],
    pub(super) pkg_tab: i32,
    pub(super) comp_style: &'a ComponentStyle,
    pub(super) positions: &'a BTreeMap<String, (i32, i32, i32, i32)>,
}

pub(super) fn render_box_grid_package_frames(
    out: &mut String,
    inputs: BoxGridPackageFrameInputs<'_>,
) {
    let BoxGridPackageFrameInputs {
        doc,
        pkg_layouts,
        pkg_frame_widths,
        pkg_frame_heights,
        pkg_tab,
        comp_style,
        positions,
    } = inputs;

    // ─────────────────────────────────────────────────────────────────────────
    // Phase 1e: Render package frames (BEFORE nodes, so nodes sit on top)
    // ─────────────────────────────────────────────────────────────────────────
    for (i, pkg) in pkg_layouts.iter().enumerate() {
        let fw = pkg_frame_widths[i];
        let fh = pkg_frame_heights[i];
        let fx = pkg.abs_x;
        let fy = pkg.abs_y;

        // Draw the outer frame first (light fill, dark border, rounded corners).
        // Use a per-frame fill color if the group header specified one (e.g. `frame "X" #LightYellow`).
        let frame_fill = pkg
            .fill_color
            .as_deref()
            .and_then(|c| {
                let token = c.trim_start_matches('#');
                crate::theme::color::parse_color_value(token)
                    .or_else(|| crate::theme::color::parse_color_value(c))
            })
            .unwrap_or_else(|| "#f8faff".to_string());
        out.push_str(&format!(
        "<rect class=\"uml-group-frame\" data-uml-group=\"{}\" x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"8\" ry=\"8\" fill=\"{frame_fill}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
        escape_text(&pkg.scope),
        comp_style.border_color
    ));
        // Full-width header band inset into the frame top.  The band uses
        // rounded corners at the top-left and top-right (matching the outer
        // frame), then flat square corners at the bottom via a cover rect.
        // This makes the dark band look like an inset header, not a floating tab.
        out.push_str(&format!(
        "<rect x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{}\" rx=\"8\" ry=\"8\" fill=\"{}\" stroke=\"none\"/>",
        pkg_tab,
        comp_style.border_color,
    ));
        // Flatten only the bottom 8px of the header band (square the bottom corners)
        out.push_str(&format!(
            "<rect x=\"{fx}\" y=\"{}\" width=\"{fw}\" height=\"8\" fill=\"{}\" stroke=\"none\"/>",
            fy + pkg_tab - 8,
            comp_style.border_color
        ));
        // Package label text in the header band (left-aligned, vertically centred)
        out.push_str(&format!(
        "<text x=\"{}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" font-weight=\"600\" fill=\"#ffffff\">{}</text>",
        fx + 8,
        fy + pkg_tab - 8,
        escape_text(&pkg.label)
    ));
        // Horizontal separator line between header band and content area
        out.push_str(&format!(
            "<line x1=\"{fx}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
            fy + pkg_tab,
            fx + fw,
            fy + pkg_tab,
            comp_style.border_color
        ));
    }

    // ── Nested sub-group frames (from collect_render_group_frames, depth > 0) ──
    // These handle nested packages like `node Rack { ... }` inside `package Edge { ... }`.
    // We draw them after top-level packages (so they appear inside), before nodes.
    {
        const CUBE_BEVEL_OFFSET: i32 = 12;
        let mut exact_extruded: BTreeMap<&str, bool> = BTreeMap::new();
        let mut unscoped_extruded: BTreeMap<&str, bool> = BTreeMap::new();
        for n in &doc.nodes {
            let is_extruded = matches!(n.kind, FamilyNodeKind::Node | FamilyNodeKind::Frame);
            exact_extruded.insert(n.name.as_str(), is_extruded);
            if let Some(alias) = n.alias.as_deref() {
                exact_extruded.insert(alias, is_extruded);
            }
            if let Some(tail) = n.name.rsplit("::").next() {
                unscoped_extruded
                    .entry(tail)
                    .and_modify(|v| *v |= is_extruded)
                    .or_insert(is_extruded);
            }
        }
        let all_group_frames = collect_render_group_frames(&doc.groups);
        let max_group_depth = all_group_frames.iter().map(|f| f.depth).max().unwrap_or(0);
        for frame in &all_group_frames {
            if frame.depth == 0 {
                // Top-level frames are already drawn above
                continue;
            }
            // Compute bounding box of all member nodes in this sub-frame,
            // accounting for the 3D cube bevel (+12px right, -12px top) on
            // `node` / `frame` shapes so bevels stay inside dashed sub-frames.
            let mut gx_min = i32::MAX;
            let mut gy_min = i32::MAX;
            let mut gx_max = i32::MIN;
            let mut gy_max = i32::MIN;
            let mut found_any = false;
            for mid in &frame.member_ids {
                // Try direct lookup, or strip namespace prefix
                let lookup_key = mid.rsplit("::").next().unwrap_or(mid.as_str()).to_string();
                let found = positions
                    .get(mid.as_str())
                    .or_else(|| positions.get(lookup_key.as_str()));
                if let Some(&(bx, by, bw, bh)) = found {
                    let has_3d_bevel = exact_extruded
                        .get(mid.as_str())
                        .or_else(|| unscoped_extruded.get(lookup_key.as_str()))
                        .copied()
                        .unwrap_or(false);
                    let bevel = if has_3d_bevel { CUBE_BEVEL_OFFSET } else { 0 };
                    gx_min = gx_min.min(bx);
                    gy_min = gy_min.min(by - bevel);
                    gx_max = gx_max.max(bx + bw + bevel);
                    gy_max = gy_max.max(by + bh);
                    found_any = true;
                }
            }
            if !found_any {
                continue;
            }
            let level_diff = max_group_depth.saturating_sub(frame.depth) as i32;
            let side_depth_outset = level_diff * 8;
            let top_depth_outset = level_diff * 14;
            let side_pad = 10 + side_depth_outset;
            let top_pad = 10 + top_depth_outset;
            let label_h = 20 + top_depth_outset;
            let fx = gx_min - side_pad;
            let fy = gy_min - top_pad - label_h;
            let fw = gx_max - gx_min + side_pad * 2;
            let fh = gy_max - gy_min + top_pad + label_h + side_pad;
            // Kind-tag suppression (#1372): use label-only (no "package " prefix)
            // for sub-frame headers in component/deployment diagrams.
            let sub_label = frame
                .label
                .as_deref()
                .filter(|l| !l.is_empty())
                .unwrap_or(frame.kind.as_str())
                .to_string();
            out.push_str(&format!(
            "<rect class=\"uml-group-frame\" data-uml-group=\"{}\" x=\"{fx}\" y=\"{fy}\" width=\"{fw}\" height=\"{fh}\" rx=\"6\" ry=\"6\" fill=\"none\" stroke=\"{}\" stroke-width=\"1.5\" stroke-dasharray=\"4 3\"/>",
            escape_text(&frame.scope),
            comp_style.border_color
        ));
            out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-family=\"monospace\" font-size=\"10\" font-weight=\"600\" fill=\"{}\">{}</text>",
            fx + 6,
            fy + 13,
            comp_style.border_color,
            escape_text(&sub_label)
        ));
        }
    }
}

/// Re-paint ONLY the header label text (not the dark band background) for each
/// top-level package frame, called AFTER edge-label backgrounds are drawn.
///
/// The dark header band is already laid down by `render_box_grid_package_frames`.
/// Edges are drawn on top of it and remain visible. Only the white label text
/// needs a final repaint so it stays readable on top of any edge-label white
/// background rects that happen to overlap the header zone. (#1374 / #1424)
pub(super) fn render_box_grid_package_header_text(
    out: &mut String,
    pkg_layouts: &[PackageLayout],
    pkg_frame_widths: &[i32],
    pkg_tab: i32,
    _border_color: &str,
) {
    for (i, pkg) in pkg_layouts.iter().enumerate() {
        let fw = pkg_frame_widths[i];
        if fw < 16 {
            continue;
        }
        let fx = pkg.abs_x;
        let fy = pkg.abs_y;
        // Re-draw header label text only (white, on top of edge-label backgrounds).
        // The dark band background is NOT repainted here — repainting it would cover
        // cross-package edge lines that pass through the header zone (#1424).
        out.push_str(&format!(
            "<text x=\"{}\" y=\"{}\" font-family=\"monospace\" font-size=\"11\" font-weight=\"600\" fill=\"#ffffff\">{}</text>",
            fx + 8,
            fy + pkg_tab - 8,
            escape_text(&pkg.label)
        ));
    }
}
