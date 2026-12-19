use std::collections::{BTreeMap, BTreeSet};

use crate::model::{FamilyDocument, FamilyNodeKind};
use crate::render::graph_layout::{EdgeSpec, NodeSize};
use crate::render_core::RouteChannel;

use super::super::class_types::ClassNodeBox;
use super::super::group_frames::ClassGroupFrameRect;

/// Visual orthogonal fan-out manifold connecting an actor node's bottom center
/// to its horizontally fanned outgoing actor→usecase polyline start points.
#[derive(Debug, Clone, Copy)]
pub(in crate::render::family) struct UsecaseFanConnector {
    pub(in crate::render::family) actor_cx: i32,
    pub(in crate::render::family) stem_top_y: i32,
    pub(in crate::render::family) bar_y: i32,
    pub(in crate::render::family) min_x: i32,
    pub(in crate::render::family) max_x: i32,
}

/// Preferred side for an actor's vertical comb corridor relative to a column of
/// usecases (either inside a system boundary or in a standalone stack).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CombSide {
    /// Corridor runs to the left of the column / boundary frame.
    Left,
    /// Corridor runs to the right of the column / boundary frame.
    Right,
    /// Bilateral corridor: row 0 enters top, deeper rows split between left and right.
    Bilateral,
}

/// Per-column geometric metadata produced by `usecase` layout for the router.
#[derive(Debug, Clone)]
pub(super) struct ColumnRouteMeta {
    pub(super) frame_rect: Option<ClassGroupFrameRect>,
    pub(super) node_order: Vec<String>,
    pub(super) comb_side: CombSide,
    /// Base x coordinate for the innermost vertical comb lane on the left side.
    pub(super) left_lane_base_x: i32,
    /// Base x coordinate for the innermost vertical comb lane on the right side.
    pub(super) right_lane_base_x: i32,
}

pub(super) struct UsecaseRouteInput<'a> {
    pub(super) document: &'a FamilyDocument,
    pub(super) gl_nodes: &'a [NodeSize],
    pub(super) gl_edges: &'a [EdgeSpec],
    pub(super) node_boxes: &'a BTreeMap<String, ClassNodeBox>,
    pub(super) node_kind: &'a BTreeMap<String, FamilyNodeKind>,
    pub(super) external_actors: &'a BTreeSet<String>,
    pub(super) node_col: &'a BTreeMap<String, usize>,
    pub(super) node_row: &'a BTreeMap<String, usize>,
    pub(super) columns: &'a [ColumnRouteMeta],
    pub(super) inter_col_gap_x: &'a BTreeMap<(usize, usize), i32>,
    pub(super) frame_top_y: Option<i32>,
    pub(super) below_frames_y: i32,
    pub(super) actor_fan_channel_bottom_y: i32,
}

pub(super) struct UsecaseRouteOutput {
    pub(super) edge_paths: BTreeMap<String, Vec<(f64, f64)>>,
    pub(super) route_channels: BTreeMap<String, RouteChannel>,
    pub(super) fan_connectors: Vec<UsecaseFanConnector>,
}

pub(super) struct ActorUsecaseRel {
    pub(super) rel_idx: usize,
    pub(super) target_id: String,
    pub(super) actor_is_from: bool,
}

pub(super) struct OtherRel {
    pub(super) rel_idx: usize,
    pub(super) from_id: String,
    pub(super) to_id: String,
}
