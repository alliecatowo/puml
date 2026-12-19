mod actor_comb;
mod labels;
mod link_routing;
mod multi_boundary;
mod nested;
mod ordering;
mod routing;
mod single_boundary;
mod sizing;
mod types;
mod unframed;

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{FamilyDocument, FamilyNodeKind};
use crate::render::graph_layout::{EdgeSpec, GraphLayout, NodeSize};
use crate::render::relation::{normalize_relation_endpoints, usecase_dependency_label};

use self::labels::place_usecase_edge_labels;
use self::multi_boundary::layout_multi_boundary;
use self::routing::{
    is_actor_node_kind, refine_column_route_meta, relation_triangle_parent_child,
    route_usecase_edges,
};
use self::single_boundary::layout_single_boundary_banded;
use self::types::{ColumnRouteMeta, UsecaseRouteInput};
use self::unframed::layout_unframed_usecase;
use super::class_types::ClassNodeBox;
use super::group_frames::{
    collect_render_group_frames, compute_group_frame_rects, RenderGroupFrame,
    CLASS_GROUP_LABEL_GAP, CLASS_GROUP_TAB_HEIGHT,
};

pub(in crate::render::family) use self::sizing::usecase_node_dimensions;
pub(in crate::render::family) use self::types::UsecaseFanConnector;

pub(in crate::render::family) struct UsecaseLayoutResult {
    pub(in crate::render::family) gl_result: GraphLayout,
    pub(in crate::render::family) node_boxes: BTreeMap<String, ClassNodeBox>,
    pub(in crate::render::family) fan_connectors: Vec<UsecaseFanConnector>,
    pub(in crate::render::family) label_overrides: BTreeMap<usize, (i32, i32)>,
}

/// Run the dedicated hierarchical + boundary-aware layout and planar edge
/// routing pass for UML UseCase diagrams.
#[allow(clippy::too_many_arguments)]
pub(in crate::render::family) fn run_usecase_layout(
    document: &FamilyDocument,
    node_dims: &[(String, i32, i32)],
    margin_x: i32,
    margin_top: i32,
    title_block_height: i32,
    header_height: i32,
) -> UsecaseLayoutResult {
    let group_frames = collect_render_group_frames(&document.groups);
    let max_group_depth = group_frames.iter().map(|f| f.depth).max().unwrap_or(0);

    // Map each node to its deepest group scope (for GlNodeSize.parent) and its
    // outermost top-level frame index (for sibling frame separation).
    let mut node_deepest_group: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut node_outer_group: BTreeMap<String, String> = BTreeMap::new();
    for frame in &group_frames {
        for mid in &frame.member_ids {
            node_deepest_group
                .entry(mid.clone())
                .and_modify(|prev| {
                    if frame.depth > prev.0 {
                        *prev = (frame.depth, frame.scope.clone());
                    }
                })
                .or_insert_with(|| (frame.depth, frame.scope.clone()));
            if frame.depth == 0 {
                node_outer_group
                    .entry(mid.clone())
                    .or_insert_with(|| frame.scope.clone());
            }
        }
    }

    let mut dim_map: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let mut node_kind: BTreeMap<String, FamilyNodeKind> = BTreeMap::new();
    let mut decl_order: Vec<String> = Vec::with_capacity(document.nodes.len());
    let mut gl_nodes: Vec<NodeSize> = Vec::with_capacity(document.nodes.len());
    let mut name_to_id: BTreeMap<String, String> = BTreeMap::new();

    for (node, (key, w, h)) in document.nodes.iter().zip(node_dims.iter()) {
        dim_map.insert(key.clone(), (*w, *h));
        node_kind.insert(key.clone(), node.kind);
        decl_order.push(key.clone());

        let parent = node_deepest_group
            .get(key)
            .or_else(|| node_deepest_group.get(&node.name))
            .map(|(_, s)| s.clone());
        gl_nodes.push(NodeSize {
            id: key.clone(),
            width: *w as f64,
            height: *h as f64,
            parent,
        });

        name_to_id.entry(key.clone()).or_insert_with(|| key.clone());
        if let Some(tail) = key.rsplit("::").next() {
            name_to_id
                .entry(tail.to_string())
                .or_insert_with(|| key.clone());
        }
        if let Some(alias) = &node.alias {
            name_to_id
                .entry(alias.clone())
                .or_insert_with(|| key.clone());
            name_to_id
                .entry(node.name.clone())
                .or_insert_with(|| key.clone());
        }
    }

    let resolve = |raw: &str| -> String {
        if let Some(id) = name_to_id.get(raw) {
            return id.clone();
        }
        if let Some((owner, _)) = raw.rsplit_once("::") {
            if let Some(id) = name_to_id.get(owner) {
                return id.clone();
            }
        }
        raw.to_string()
    };

    let gl_edges: Vec<EdgeSpec> = document
        .relations
        .iter()
        .enumerate()
        .map(|(i, rel)| {
            let (fn_, tn_, _) = normalize_relation_endpoints(&rel.from, &rel.to, &rel.arrow);
            EdgeSpec {
                id: format!("r{i}"),
                from: resolve(&fn_),
                to: resolve(&tn_),
                label: rel.label.clone(),
            }
        })
        .collect();

    // Collect top-level frames in declaration order of `document.groups`.
    let top_frames: Vec<&RenderGroupFrame> = {
        let mut by_scope: BTreeMap<&str, &RenderGroupFrame> = BTreeMap::new();
        for f in &group_frames {
            if f.depth == 0 {
                by_scope.entry(f.scope.as_str()).or_insert(f);
            }
        }
        let mut ordered = Vec::new();
        let mut seen = BTreeSet::new();
        for g in &document.groups {
            let scope = g
                .label
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or(&g.kind);
            if seen.insert(scope.to_string()) {
                if let Some(frame) = by_scope.get(scope) {
                    ordered.push(*frame);
                }
            }
        }
        for (scope, frame) in by_scope {
            if seen.insert(scope.to_string()) {
                ordered.push(frame);
            }
        }
        ordered
    };

    // External actors = actor-kind nodes NOT belonging to any group frame.
    let external_actors: BTreeSet<String> = decl_order
        .iter()
        .filter(|id| {
            node_kind.get(*id).copied().is_some_and(is_actor_node_kind)
                && !node_outer_group.contains_key(*id)
        })
        .cloned()
        .collect();

    // Extract semantic relation structures.
    let mut actor_children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut actor_parent: BTreeMap<String, String> = BTreeMap::new();
    let mut actor_targets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut target_actors: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut non_actor_edges: Vec<(String, String, i32)> = Vec::new();

    for (rel_idx, rel) in document.relations.iter().enumerate() {
        let Some(e) = gl_edges.get(rel_idx) else {
            continue;
        };
        if e.from == e.to {
            continue;
        }
        let (_, _, norm_arrow) = normalize_relation_endpoints(&rel.from, &rel.to, &rel.arrow);
        let from_ext = external_actors.contains(&e.from);
        let to_ext = external_actors.contains(&e.to);

        if from_ext && to_ext {
            if let Some((parent, child)) =
                relation_triangle_parent_child(&e.from, &e.to, &norm_arrow)
            {
                if parent != child && !actor_parent.contains_key(&child) {
                    actor_parent.insert(child.clone(), parent.clone());
                    actor_children.entry(parent).or_default().push(child);
                }
            }
            continue;
        }
        if from_ext && !to_ext {
            actor_targets
                .entry(e.from.clone())
                .or_default()
                .push(e.to.clone());
            target_actors
                .entry(e.to.clone())
                .or_default()
                .push(e.from.clone());
            continue;
        }
        if to_ext && !from_ext {
            actor_targets
                .entry(e.to.clone())
                .or_default()
                .push(e.from.clone());
            target_actors
                .entry(e.from.clone())
                .or_default()
                .push(e.to.clone());
            continue;
        }
        let display_lbl = usecase_dependency_label(rel.label.as_deref())
            .or_else(|| usecase_dependency_label(rel.stereotype.as_deref()))
            .or(rel.label.as_deref())
            .or(rel.stereotype.as_deref());
        let lbl_px = display_lbl
            .map(|s| {
                s.lines()
                    .map(|l| l.chars().count() as i32 * 7)
                    .max()
                    .unwrap_or(0)
            })
            .unwrap_or(0);
        non_actor_edges.push((e.from.clone(), e.to.clone(), lbl_px));
    }

    let has_actor_gen = !actor_parent.is_empty();
    let content_top_y = margin_top + title_block_height;

    let mut positions: BTreeMap<String, (i32, i32)> = BTreeMap::new();
    let mut node_col: BTreeMap<String, usize> = BTreeMap::new();
    let mut node_row: BTreeMap<String, usize> = BTreeMap::new();
    let mut columns: Vec<ColumnRouteMeta> = Vec::new();
    let mut inter_col_gap_x: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    let mut frame_top_y: Option<i32> = None;

    if top_frames.is_empty() {
        // ── Regime 1: Free-standing usecase / actor diagram (no boundary frames) ──
        layout_unframed_usecase(
            &decl_order,
            &dim_map,
            &external_actors,
            &actor_children,
            &actor_parent,
            &actor_targets,
            &non_actor_edges,
            margin_x,
            content_top_y,
            &mut positions,
            &mut node_col,
            &mut node_row,
            &mut columns,
        );
    } else if top_frames.len() == 1
        && max_group_depth == 0
        && !external_actors.is_empty()
        && (has_actor_gen || external_actors.len() >= 2)
    {
        // ── Regime 3: Single system boundary with actor hierarchy / multiple actors ──
        let f_top = layout_single_boundary_banded(
            top_frames[0],
            max_group_depth,
            &decl_order,
            &dim_map,
            &external_actors,
            &actor_children,
            &actor_parent,
            &actor_targets,
            &target_actors,
            &non_actor_edges,
            margin_x,
            content_top_y,
            &mut positions,
            &mut node_col,
            &mut node_row,
            &mut columns,
            &mut inter_col_gap_x,
        );
        frame_top_y = Some(f_top);
    } else {
        // ── Regime 2: Multiple sibling boundaries (or single boundary with ≤1 actor) ──
        let f_top = layout_multi_boundary(
            &top_frames,
            &group_frames,
            max_group_depth,
            &decl_order,
            &dim_map,
            &external_actors,
            &node_outer_group,
            &actor_children,
            &actor_parent,
            &actor_targets,
            &non_actor_edges,
            margin_x,
            content_top_y,
            &mut positions,
            &mut node_col,
            &mut node_row,
            &mut columns,
            &mut inter_col_gap_x,
        );
        frame_top_y = Some(f_top);
    }

    // Safety invariant: guarantee every declared node has a distinct, non-overlapping
    // entry in `positions`, `node_col`, and `node_row` so `node_boxes` and
    // `gl_result.scene.nodes` can never omit or stack a node on a fallback coordinate.
    let missing_nodes: Vec<String> = decl_order
        .iter()
        .filter(|id| !positions.contains_key(*id))
        .cloned()
        .collect();
    debug_assert!(
        missing_nodes.is_empty(),
        "usecase layout left nodes unplaced: {missing_nodes:?}"
    );
    if !missing_nodes.is_empty() {
        let mut fx = positions
            .iter()
            .map(|(id, &(x, _))| x + dim_map.get(id).map_or(120, |d| d.0))
            .max()
            .unwrap_or(margin_x)
            + 56;
        let mut fy = content_top_y + 24;
        let fallback_col = columns.len();
        for (ri, id) in missing_nodes.iter().enumerate() {
            let (w, h) = dim_map.get(id).copied().unwrap_or((120, 46));
            positions.insert(id.clone(), (fx, fy));
            node_col.insert(id.clone(), fallback_col);
            node_row.insert(id.clone(), ri);
            fy += h + 32;
            let _ = w;
        }
        fx = fx.max(margin_x);
        let _ = fx;
    }

    // Build `node_boxes` with primary, alias, and unscoped lookup keys.
    let mut node_boxes: BTreeMap<String, ClassNodeBox> = BTreeMap::new();
    for (node, (key, w, h)) in document.nodes.iter().zip(node_dims.iter()) {
        let (nx, ny) = positions
            .get(key)
            .copied()
            .expect("every declared usecase node must be placed before building node_boxes");
        let nb = ClassNodeBox {
            x: nx,
            y: ny,
            w: *w,
            h: *h,
            header_h: header_height,
        };
        node_boxes.insert(key.clone(), nb);
        if node.alias.is_some() {
            node_boxes.entry(node.name.clone()).or_insert(nb);
        }
        if key.contains("::") {
            if let Some(unscoped) = key.rsplit("::").next() {
                node_boxes.entry(unscoped.to_string()).or_insert(nb);
            }
        }
    }

    // Attach exact rendered group frame rectangles (with bottom-up nested child
    // enclosure) to column route metadata and `group_bounds` / `RenderScene`.
    let mut frame_by_scope =
        compute_group_frame_rects(&group_frames, max_group_depth, &node_boxes, true);
    let mut group_bounds: BTreeMap<String, (f64, f64, f64, f64)> = frame_by_scope
        .iter()
        .map(|(scope, rect)| {
            (
                scope.clone(),
                (rect.x as f64, rect.y as f64, rect.w as f64, rect.h as f64),
            )
        })
        .collect();
    refine_column_route_meta(
        &top_frames,
        &frame_by_scope,
        &node_outer_group,
        &actor_targets,
        &mut columns,
        &mut inter_col_gap_x,
        &mut frame_top_y,
    );

    let below_frames_y = frame_by_scope
        .values()
        .map(|r| r.y + r.h)
        .chain(node_boxes.values().map(|b| b.y + b.h))
        .max()
        .unwrap_or(content_top_y + 100);
    let actor_fan_channel_bottom_y = node_boxes
        .iter()
        .filter(|(k, _)| !external_actors.contains(*k))
        .map(|(_, b)| b.y)
        .min()
        .unwrap_or(content_top_y + 120)
        - 14;

    let route_out = route_usecase_edges(&UsecaseRouteInput {
        document,
        gl_nodes: &gl_nodes,
        gl_edges: &gl_edges,
        node_boxes: &node_boxes,
        node_kind: &node_kind,
        external_actors: &external_actors,
        node_col: &node_col,
        node_row: &node_row,
        columns: &columns,
        inter_col_gap_x: &inter_col_gap_x,
        frame_top_y,
        below_frames_y,
        actor_fan_channel_bottom_y,
    });

    // If any routed edge extends slightly left of `margin_x` (e.g. outside-left
    // comb lanes on leftmost column), shift ALL coordinates rightward so every
    // visible element sits cleanly inside `[margin_x, canvas_width - margin_x]`.
    let min_x_seen = positions
        .values()
        .map(|(x, _)| *x)
        .chain(frame_by_scope.values().map(|r| r.x))
        .chain(
            route_out
                .edge_paths
                .values()
                .flat_map(|pts| pts.iter().map(|(x, _)| *x as i32)),
        )
        .chain(route_out.fan_connectors.iter().map(|fc| fc.min_x))
        .min()
        .unwrap_or(margin_x);
    let shift_x = if min_x_seen < margin_x {
        margin_x - min_x_seen
    } else {
        0
    };

    let mut final_edge_paths = route_out.edge_paths;
    let mut final_route_channels = route_out.route_channels;
    let mut final_fan_connectors = route_out.fan_connectors;

    if shift_x > 0 {
        for pos in positions.values_mut() {
            pos.0 += shift_x;
        }
        for bx in node_boxes.values_mut() {
            bx.x += shift_x;
        }
        for fr in frame_by_scope.values_mut() {
            fr.x += shift_x;
        }
        for gb in group_bounds.values_mut() {
            gb.0 += shift_x as f64;
        }
        for pts in final_edge_paths.values_mut() {
            for pt in pts.iter_mut() {
                pt.0 += shift_x as f64;
            }
        }
        for ch in final_route_channels.values_mut() {
            ch.bounds.origin.x += shift_x as f64;
        }
        for fc in &mut final_fan_connectors {
            fc.actor_cx += shift_x;
            fc.min_x += shift_x;
            fc.max_x += shift_x;
        }
    }

    // Place edge labels cleanly off vertical strokes and clear of all nodes,
    // frames, headers, and sibling labels.
    let group_top_reserve = if group_frames.is_empty() {
        0
    } else {
        ((max_group_depth as i32) + 1) * (CLASS_GROUP_TAB_HEIGHT + CLASS_GROUP_LABEL_GAP)
    };
    let canvas_margin_y = content_top_y + group_top_reserve;
    let label_placement = place_usecase_edge_labels(
        document,
        &gl_edges,
        &final_edge_paths,
        &node_boxes,
        &frame_by_scope,
        &final_fan_connectors,
        margin_x,
        canvas_margin_y,
    );

    let node_positions: BTreeMap<String, (f64, f64)> = positions
        .iter()
        .map(|(id, &(x, y))| (id.clone(), (x as f64, y as f64)))
        .collect();
    let node_ranks: BTreeMap<String, usize> = node_row.clone();

    let max_right = node_boxes
        .values()
        .map(|b| b.x + b.w)
        .chain(group_bounds.values().map(|(x, _, w, _)| (*x + *w) as i32))
        .chain(
            final_edge_paths
                .values()
                .flat_map(|pts| pts.iter().map(|(x, _)| *x as i32)),
        )
        .chain(final_fan_connectors.iter().map(|fc| fc.max_x))
        .chain(
            label_placement
                .label_boxes
                .values()
                .map(|r| r.max_x().ceil() as i32 + 8),
        )
        .max()
        .unwrap_or(margin_x + 200);
    let max_bottom = node_boxes
        .values()
        .map(|b| b.y + b.h)
        .chain(group_bounds.values().map(|(_, y, _, h)| (*y + *h) as i32))
        .chain(
            final_edge_paths
                .values()
                .flat_map(|pts| pts.iter().map(|(_, y)| *y as i32)),
        )
        .chain(
            label_placement
                .label_boxes
                .values()
                .map(|r| r.max_y().ceil() as i32 + 4),
        )
        .max()
        .unwrap_or(content_top_y + 100);

    let mut gl_result = GraphLayout {
        node_positions,
        node_ranks,
        edge_paths: final_edge_paths,
        route_channels: final_route_channels,
        group_bounds,
        canvas_width: (max_right + margin_x) as f64,
        canvas_height: (max_bottom + margin_x) as f64,
        scene: Default::default(),
    };
    gl_result.rebuild_scene(&gl_nodes, &gl_edges);
    // Sync placed edge label geometry into the typed `RenderScene` so geometry
    // validation inspects the exact rendered label bounds.
    for (edge_id, edge) in &mut gl_result.scene.edges {
        if let Some(&bounds) = label_placement.label_boxes.get(edge_id) {
            for lbl in &mut edge.labels {
                lbl.bounds = bounds;
            }
        }
    }

    UsecaseLayoutResult {
        gl_result,
        node_boxes,
        fan_connectors: final_fan_connectors,
        label_overrides: label_placement.label_overrides,
    }
}
