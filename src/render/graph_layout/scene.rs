use super::{EdgeSpec, NodeSize};
use crate::render::layout_constants::PKG_TAB_HEIGHT;
use crate::render_core::{
    text_metrics::estimate_text_width_f64, Anchor, GroupFrame, LabelBox, LabelRole, NodeBox, Point,
    Polyline, Port, PortSide, Rect, RenderScene, RouteChannel, SceneEdge, SceneGroup, SceneNode,
};
use std::collections::BTreeMap;

pub(super) struct SceneBuildInput<'a> {
    pub nodes: &'a [NodeSize],
    pub edges: &'a [EdgeSpec],
    pub node_positions: &'a BTreeMap<String, (f64, f64)>,
    pub edge_paths: &'a BTreeMap<String, Vec<(f64, f64)>>,
    pub route_channels: &'a BTreeMap<String, RouteChannel>,
    pub group_bounds: &'a BTreeMap<String, (f64, f64, f64, f64)>,
    pub canvas_width: f64,
    pub canvas_height: f64,
}

pub(super) fn build_render_scene(input: SceneBuildInput<'_>) -> RenderScene {
    let mut scene = RenderScene::new(Rect::new(0.0, 0.0, input.canvas_width, input.canvas_height));
    let node_by_id: BTreeMap<&str, &NodeSize> =
        input.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut children_by_group: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for node in input.nodes {
        if let Some(parent) = &node.parent {
            children_by_group
                .entry(parent.clone())
                .or_default()
                .push(node.id.clone());
        }
        let Some(&(x, y)) = input.node_positions.get(&node.id) else {
            continue;
        };
        let bounds = Rect::new(x, y, node.width, node.height);
        let label = centered_label(
            format!("node:{}:label", node.id),
            node.id.clone(),
            bounds,
            Some(node.id.clone()),
            LabelRole::Node,
        );
        let node_box = NodeBox {
            id: node.id.clone(),
            bounds,
            ports: default_node_ports(&node.id, bounds),
            labels: vec![label],
        };
        scene.add_node(SceneNode {
            id: node.id.clone(),
            node_box,
        });
    }

    for (group_id, &(x, y, width, height)) in input.group_bounds {
        let bounds = Rect::new(x, y, width, height);
        let header = Some(Rect::new(x, y, width, (PKG_TAB_HEIGHT as f64).min(height)));
        let mut child_node_ids = children_by_group.remove(group_id).unwrap_or_default();
        child_node_ids.sort();
        let labels = vec![LabelBox {
            id: format!("group:{group_id}:label"),
            text: group_id.clone(),
            bounds: Rect::new(
                x + 8.0,
                y + 4.0,
                (estimate_text_width_f64(group_id, 14.0) + 8.0).max(12.0),
                14.0,
            ),
            owner_id: Some(group_id.clone()),
            role: LabelRole::Group,
        }];
        scene.add_group(SceneGroup {
            id: group_id.clone(),
            frame: GroupFrame {
                id: group_id.clone(),
                bounds,
                header,
                child_node_ids,
                labels,
            },
        });
    }

    let edge_route_channel_ids = route_channel_ids_by_edge(input.route_channels);
    for edge in input.edges {
        let points = input
            .edge_paths
            .get(&edge.id)
            .map(|path| {
                path.iter()
                    .map(|(x, y)| Point::new(*x, *y))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let route = Polyline::new(points);
        let source_point = route.first().unwrap_or_else(|| {
            node_rect(&edge.from, &node_by_id, input.node_positions)
                .map(Rect::center)
                .unwrap_or(Point::new(0.0, 0.0))
        });
        let target_point = route.last().unwrap_or_else(|| {
            node_rect(&edge.to, &node_by_id, input.node_positions)
                .map(Rect::center)
                .unwrap_or(Point::new(0.0, 0.0))
        });
        let source_rect = node_rect(&edge.from, &node_by_id, input.node_positions);
        let target_rect = node_rect(&edge.to, &node_by_id, input.node_positions);
        // Collect node rects for collision testing in edge_label_box.
        let node_rects: Vec<Rect> = input
            .nodes
            .iter()
            .filter_map(|n| {
                let &(nx, ny) = input.node_positions.get(&n.id)?;
                Some(Rect::new(nx, ny, n.width, n.height))
            })
            .collect();
        let labels = edge
            .label
            .as_ref()
            .map(|label| edge_label_box(&edge.id, label, &route, &node_rects))
            .into_iter()
            .collect();
        let source_anchor = anchor_for_endpoint(
            &edge.id,
            "source",
            &edge.from,
            source_point,
            source_rect,
            scene.nodes.get_mut(&edge.from),
        );
        let target_anchor = anchor_for_endpoint(
            &edge.id,
            "target",
            &edge.to,
            target_point,
            target_rect,
            scene.nodes.get_mut(&edge.to),
        );
        scene.add_edge(SceneEdge {
            id: edge.id.clone(),
            from: edge.from.clone(),
            to: edge.to.clone(),
            route,
            route_channel_ids: edge_route_channel_ids
                .get(&edge.id)
                .cloned()
                .unwrap_or_default(),
            source_anchor,
            target_anchor,
            labels,
        });
    }

    scene.route_channels = input.route_channels.clone();
    scene.fit_viewport_to_visible_bounds();
    scene
}

fn route_channel_ids_by_edge(
    route_channels: &BTreeMap<String, RouteChannel>,
) -> BTreeMap<String, Vec<String>> {
    let mut ids_by_edge: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (channel_id, channel) in route_channels {
        for edge_id in &channel.owner_edge_ids {
            ids_by_edge
                .entry(edge_id.clone())
                .or_default()
                .push(channel_id.clone());
        }
    }
    ids_by_edge
}

fn node_rect(
    node_id: &str,
    node_by_id: &BTreeMap<&str, &NodeSize>,
    node_positions: &BTreeMap<String, (f64, f64)>,
) -> Option<Rect> {
    let node = node_by_id.get(node_id)?;
    let &(x, y) = node_positions.get(node_id)?;
    Some(Rect::new(x, y, node.width, node.height))
}

fn centered_label(
    id: String,
    text: String,
    owner_bounds: Rect,
    owner_id: Option<String>,
    role: LabelRole,
) -> LabelBox {
    let width = estimate_text_width_f64(&text, 14.0).max(8.0);
    let height = 14.0;
    let center = owner_bounds.center();
    LabelBox {
        id,
        text,
        bounds: Rect::new(
            center.x - width / 2.0,
            center.y - height / 2.0,
            width,
            height,
        ),
        owner_id,
        role,
    }
}

fn edge_label_box(edge_id: &str, text: &str, route: &Polyline, node_rects: &[Rect]) -> LabelBox {
    let width = (estimate_text_width_f64(text, 14.0) + 12.0).max(18.0);
    let height = 14.0;

    // Pin the label to the ARCLENGTH midpoint of the full polyline so it stays
    // visually centred on the edge, even when one segment is much longer than
    // the others (which caused labels to drift into the canvas gutter).
    let segments = route.segments();
    let total_len: f64 = segments.iter().map(|s| s.length()).sum();
    let placement = if total_len < f64::EPSILON || segments.is_empty() {
        Rect::new(0.0, 0.0, width, height)
    } else {
        let half = total_len / 2.0;
        let mut acc = 0.0;
        // Find the segment that straddles the arclength midpoint, then
        // interpolate within it to get the exact midpoint position.
        let mut mid_seg = segments[0];
        let mut t = 0.5;
        for seg in &segments {
            let seg_len = seg.length();
            if acc + seg_len >= half {
                mid_seg = *seg;
                t = if seg_len < f64::EPSILON {
                    0.5
                } else {
                    (half - acc) / seg_len
                };
                break;
            }
            acc += seg_len;
        }
        let center = Point::new(
            mid_seg.start.x + t * (mid_seg.end.x - mid_seg.start.x),
            mid_seg.start.y + t * (mid_seg.end.y - mid_seg.start.y),
        );
        if mid_seg.is_horizontal() {
            Rect::new(
                center.x - width / 2.0,
                center.y - height - 8.0,
                width,
                height,
            )
        } else {
            // For vertical (and diagonal) segments, default to centering the
            // label on the edge. Only push the label to the right when it would
            // otherwise overlap an existing node's bounding box — this prevents
            // the speculative +8px offset from stranding the label far from the
            // edge on sparse diagrams where no collision would occur.
            let centered = Rect::new(
                center.x - width / 2.0,
                center.y - height / 2.0,
                width,
                height,
            );
            let collides = node_rects.iter().any(|nr| rects_overlap(centered, *nr));
            if collides {
                Rect::new(center.x + 8.0, center.y - height / 2.0, width, height)
            } else {
                centered
            }
        }
    };
    LabelBox {
        id: format!("edge:{edge_id}:label"),
        text: text.to_string(),
        bounds: placement,
        owner_id: Some(edge_id.to_string()),
        role: LabelRole::Edge,
    }
}

/// Returns `true` when two axis-aligned rectangles overlap (share interior area).
fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.min_x() < b.max_x() && a.max_x() > b.min_x() && a.min_y() < b.max_y() && a.max_y() > b.min_y()
}

fn default_node_ports(node_id: &str, bounds: Rect) -> Vec<Port> {
    vec![
        port(
            node_id,
            PortSide::Top,
            Point::new(bounds.center().x, bounds.min_y()),
        ),
        port(
            node_id,
            PortSide::Right,
            Point::new(bounds.max_x(), bounds.center().y),
        ),
        port(
            node_id,
            PortSide::Bottom,
            Point::new(bounds.center().x, bounds.max_y()),
        ),
        port(
            node_id,
            PortSide::Left,
            Point::new(bounds.min_x(), bounds.center().y),
        ),
        port(node_id, PortSide::Center, bounds.center()),
    ]
}

fn port(node_id: &str, side: PortSide, position: Point) -> Port {
    Port {
        id: format!("{node_id}:{}", port_side_name(side)),
        node_id: node_id.to_string(),
        side,
        position,
    }
}

fn anchor_for_endpoint(
    edge_id: &str,
    role: &str,
    node_id: &str,
    position: Point,
    node_bounds: Option<Rect>,
    scene_node: Option<&mut SceneNode>,
) -> Anchor {
    let mut matched_port = scene_node.as_ref().and_then(|node| {
        node.node_box
            .ports
            .iter()
            .find(|candidate| candidate.position.distance_to(position) <= 0.5)
            .cloned()
    });
    if matched_port.is_none() {
        if let Some(bounds) = node_bounds {
            if let Some(side) = boundary_port_side(position, bounds) {
                let fanned = Port {
                    id: format!(
                        "{node_id}:{}:slot_{}_{}",
                        port_side_name(side),
                        position.x.round() as i64,
                        position.y.round() as i64
                    ),
                    node_id: node_id.to_string(),
                    side,
                    position,
                };
                if let Some(node) = scene_node {
                    node.node_box.ports.push(fanned.clone());
                }
                matched_port = Some(fanned);
            }
        }
    }
    Anchor {
        id: format!("{edge_id}:{role}"),
        owner_id: node_id.to_string(),
        position,
        port: matched_port,
    }
}

fn boundary_port_side(position: Point, bounds: Rect) -> Option<PortSide> {
    const TOL: f64 = 0.5;
    let in_x = position.x >= bounds.min_x() - TOL && position.x <= bounds.max_x() + TOL;
    let in_y = position.y >= bounds.min_y() - TOL && position.y <= bounds.max_y() + TOL;
    if in_x && (position.y - bounds.min_y()).abs() <= TOL {
        Some(PortSide::Top)
    } else if in_x && (position.y - bounds.max_y()).abs() <= TOL {
        Some(PortSide::Bottom)
    } else if in_y && (position.x - bounds.min_x()).abs() <= TOL {
        Some(PortSide::Left)
    } else if in_y && (position.x - bounds.max_x()).abs() <= TOL {
        Some(PortSide::Right)
    } else {
        None
    }
}

fn port_side_name(side: PortSide) -> &'static str {
    match side {
        PortSide::Top => "top",
        PortSide::Right => "right",
        PortSide::Bottom => "bottom",
        PortSide::Left => "left",
        PortSide::Center => "center",
    }
}

// ─────────────────────────────────────────────────────────────────────────────
