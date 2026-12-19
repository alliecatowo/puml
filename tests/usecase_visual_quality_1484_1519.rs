//! Geometric and parser regression tests for PUML use case diagram visual
//! quality (#1484 multi-system boundaries, #1519 actor generalization routing).
//!
//! Enforces general geometric invariants directly on rendered SVG coordinates
//! and typed `RenderScene` geometry — zero overlapping sibling frames, zero
//! edge crossings, endpoint attachment to real target ovals, intra-boundary
//! route containment, zero ellipse text overflow, actor feet/label clearance,
//! header-tab clearance, determinism, and usecase scoping parser behavior.

use puml::ast::StatementKind;
use puml::model::{FamilyNodeKind, NormalizedDocument};
use puml::render_core::GeometryIssue;
use roxmltree::Document;

const USECASE_01: &str = include_str!("../docs/examples/usecase/01_basic.puml");
const USECASE_02: &str = include_str!("../docs/examples/usecase/02_with_actors.puml");
const USECASE_03: &str = include_str!("../docs/examples/usecase/03_extends_includes.puml");
const USECASE_04: &str = include_str!("../docs/examples/usecase/04_with_packages.puml");
const USECASE_05: &str =
    include_str!("../docs/examples/usecase/05_actor_generalization_system_boundary.puml");
const USECASE_06: &str = include_str!("../docs/examples/usecase/06_multi_system_boundary.puml");
const USECASE_07: &str = include_str!("../docs/examples/usecase/07_business_variants.puml");
const USECASE_08: &str = include_str!("../docs/examples/usecase/08_inline_element_style.puml");

#[derive(Debug, Clone)]
struct FrameRect {
    group: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    fill: String,
}

#[derive(Debug, Clone)]
struct EdgeLabelGeom {
    x: f64,
    y: f64,
    text: String,
}

#[derive(Debug, Clone)]
struct EdgeGeom {
    from: String,
    to: String,
    points: Vec<(f64, f64)>,
}

#[derive(Debug, Clone)]
struct EllipseGeom {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    label: Option<String>,
}

fn render_svg(src: &str) -> String {
    puml::render_source_to_svg(src).expect("usecase source should render cleanly")
}

fn parse_frames(svg: &str) -> Vec<FrameRect> {
    let doc = Document::parse(svg).expect("valid SVG");
    let mut frames = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() == "rect" && node.attribute("class") == Some("uml-group-frame") {
            let group = node.attribute("data-uml-group").unwrap_or("").to_string();
            let x = node
                .attribute("x")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let y = node
                .attribute("y")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let w = node
                .attribute("width")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let h = node
                .attribute("height")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let fill = node.attribute("fill").unwrap_or("").to_string();
            frames.push(FrameRect {
                group,
                x,
                y,
                w,
                h,
                fill,
            });
        }
    }
    frames
}

fn parse_edge_labels(svg: &str) -> Vec<EdgeLabelGeom> {
    let doc = Document::parse(svg).expect("valid SVG");
    let mut labels = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() != "text" {
            continue;
        }
        let cls = node.attribute("class").unwrap_or("");
        if !cls.contains("uml-edge-label") {
            continue;
        }
        let x = node
            .attribute("x")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        let y = node
            .attribute("y")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        let text: String = node
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>()
            .trim()
            .to_string();
        if !text.is_empty() {
            labels.push(EdgeLabelGeom { x, y, text });
        }
    }
    labels
}

fn frame_encloses(parent: &FrameRect, child: &FrameRect, min_margin: f64) -> bool {
    child.x >= parent.x + min_margin
        && child.x + child.w <= parent.x + parent.w - min_margin
        && child.y >= parent.y + 24.0
        && child.y + child.h <= parent.y + parent.h - min_margin
}

fn ellipse_inside_frame(el: &EllipseGeom, frame: &FrameRect) -> bool {
    (el.cx - el.rx) >= frame.x
        && (el.cx + el.rx) <= frame.x + frame.w
        && (el.cy - el.ry) >= frame.y + 24.0
        && (el.cy + el.ry) <= frame.y + frame.h
}

fn ellipse_outside_frame(el: &EllipseGeom, frame: &FrameRect) -> bool {
    (el.cx + el.rx) <= frame.x
        || (el.cx - el.rx) >= frame.x + frame.w
        || (el.cy + el.ry) <= frame.y
        || (el.cy - el.ry) >= frame.y + frame.h
}

fn assert_no_stroke_through_edge_labels(name: &str, svg: &str) {
    let edges = parse_edges(svg);
    let labels = parse_edge_labels(svg);
    let (w, h) = parse_svg_size(svg);
    for lbl in &labels {
        // Conservative monospace 11px half-width (7 px/char -> 3.5 px half).
        let half_w = (lbl.text.chars().count() as f64) * 3.5;
        let x0 = lbl.x - half_w;
        let x1 = lbl.x + half_w;
        let y0 = lbl.y - 10.0;
        let y1 = lbl.y + 2.0;
        assert!(
            x0 >= 0.0 && x1 <= w && y0 >= 0.0 && y1 <= h,
            "{name}: label '{}' at ({}, {}) escapes SVG bounds {w}x{h}",
            lbl.text,
            lbl.x,
            lbl.y
        );
        for edge in &edges {
            for seg in edge.points.windows(2) {
                let (ax, ay) = seg[0];
                let (bx, by) = seg[1];
                let intersects = if (ax - bx).abs() < 1e-6 {
                    let ymin = ay.min(by);
                    let ymax = ay.max(by);
                    ax >= x0 - 1.0 && ax <= x1 + 1.0 && ymax >= y0 && ymin <= y1
                } else if (ay - by).abs() < 1e-6 {
                    let xmin = ax.min(bx);
                    let xmax = ax.max(bx);
                    ay >= y0 - 1.0 && ay <= y1 + 1.0 && xmax >= x0 && xmin <= x1
                } else {
                    (0..=16).any(|k| {
                        let t = k as f64 / 16.0;
                        let px = ax + (bx - ax) * t;
                        let py = ay + (by - ay) * t;
                        px >= x0 - 1.0 && px <= x1 + 1.0 && py >= y0 - 1.0 && py <= y1 + 1.0
                    })
                };
                assert!(
                    !intersects,
                    "{name}: edge {}->{} segment {:?}->{:?} runs through label '{}' bbox [{x0:.1}..{x1:.1}, {y0:.1}..{y1:.1}]",
                    edge.from,
                    edge.to,
                    seg[0],
                    seg[1],
                    lbl.text
                );
            }
        }
    }
    // Also ensure no two edge labels overlap each other.
    for i in 0..labels.len() {
        for j in (i + 1)..labels.len() {
            let a = &labels[i];
            let b = &labels[j];
            let ahw = (a.text.chars().count() as f64) * 3.5;
            let bhw = (b.text.chars().count() as f64) * 3.5;
            let overlap = (a.x + ahw) > (b.x - bhw)
                && (b.x + bhw) > (a.x - ahw)
                && (a.y + 2.0) > (b.y - 10.0)
                && (b.y + 2.0) > (a.y - 10.0);
            assert!(
                !overlap,
                "{name}: edge labels '{}' ({},{}) and '{}' ({},{}) overlap",
                a.text, a.x, a.y, b.text, b.x, b.y
            );
        }
    }
}

fn parse_edges(svg: &str) -> Vec<EdgeGeom> {
    let doc = Document::parse(svg).expect("valid SVG");
    let mut edges = Vec::new();
    for node in doc.descendants() {
        let cls = node.attribute("class").unwrap_or("");
        if !cls.contains("uml-relation") {
            continue;
        }
        let from = node.attribute("data-uml-from").unwrap_or("").to_string();
        let to = node.attribute("data-uml-to").unwrap_or("").to_string();
        let points = match node.tag_name().name() {
            "polyline" => node
                .attribute("points")
                .unwrap_or("")
                .split_whitespace()
                .filter_map(|tok| {
                    let (xs, ys) = tok.split_once(',')?;
                    Some((xs.parse::<f64>().ok()?, ys.parse::<f64>().ok()?))
                })
                .collect(),
            "line" => {
                let x1 = node
                    .attribute("x1")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                let y1 = node
                    .attribute("y1")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                let x2 = node
                    .attribute("x2")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                let y2 = node
                    .attribute("y2")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0);
                vec![(x1, y1), (x2, y2)]
            }
            _ => Vec::new(),
        };
        if points.len() >= 2 {
            edges.push(EdgeGeom { from, to, points });
        }
    }
    edges
}

fn parse_ellipses(svg: &str) -> Vec<EllipseGeom> {
    let doc = Document::parse(svg).expect("valid SVG");
    let mut texts: Vec<(f64, f64, String)> = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() == "text" {
            let x = node
                .attribute("x")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let y = node
                .attribute("y")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            if let Some(t) = node.text() {
                texts.push((x, y, t.trim().to_string()));
            }
        }
    }
    let mut ellipses = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() == "ellipse" {
            let cx = node
                .attribute("cx")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let cy = node
                .attribute("cy")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let rx = node
                .attribute("rx")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let ry = node
                .attribute("ry")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0);
            let label = texts
                .iter()
                .find(|(tx, ty, _)| (tx - cx).abs() <= 2.0 && (ty - cy).abs() <= 12.0)
                .map(|(_, _, s)| s.clone());
            ellipses.push(EllipseGeom {
                cx,
                cy,
                rx,
                ry,
                label,
            });
        }
    }
    ellipses
}

fn parse_svg_size(svg: &str) -> (f64, f64) {
    let doc = Document::parse(svg).expect("valid SVG");
    let root = doc.root_element();
    let w = root
        .attribute("width")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let h = root
        .attribute("height")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    (w, h)
}

fn rects_overlap(a: &FrameRect, b: &FrameRect, min_gap: f64) -> bool {
    let a_r = a.x + a.w;
    let a_b = a.y + a.h;
    let b_r = b.x + b.w;
    let b_b = b.y + b.h;
    (a_r + min_gap) > b.x && (b_r + min_gap) > a.x && (a_b + min_gap) > b.y && (b_b + min_gap) > a.y
}

fn orient(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

/// Strict interior segment-segment crossing test (returns true when two segments
/// strictly cross each other at an interior point, not merely touching at a shared
/// endpoint).
fn segments_properly_cross(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    const EPS: f64 = 1e-6;
    let o1 = orient(a, b, c);
    let o2 = orient(a, b, d);
    let o3 = orient(c, d, a);
    let o4 = orient(c, d, b);
    ((o1 > EPS && o2 < -EPS) || (o1 < -EPS && o2 > EPS))
        && ((o3 > EPS && o4 < -EPS) || (o3 < -EPS && o4 > EPS))
}

fn count_edge_crossings(edges: &[EdgeGeom]) -> Vec<(String, String)> {
    let mut crossings = Vec::new();
    for i in 0..edges.len() {
        for j in (i + 1)..edges.len() {
            let ea = &edges[i];
            let eb = &edges[j];
            'pair: for sa in ea.points.windows(2) {
                for sb in eb.points.windows(2) {
                    if segments_properly_cross(sa[0], sa[1], sb[0], sb[1]) {
                        crossings.push((
                            format!("{}->{}", ea.from, ea.to),
                            format!("{}->{}", eb.from, eb.to),
                        ));
                        break 'pair;
                    }
                }
            }
        }
    }
    crossings
}

fn segment_intersects_rect_interior(
    a: (f64, f64),
    b: (f64, f64),
    rx: f64,
    ry: f64,
    rw: f64,
    rh: f64,
) -> bool {
    let x_min = a.0.min(b.0);
    let x_max = a.0.max(b.0);
    let y_min = a.1.min(b.1);
    let y_max = a.1.max(b.1);
    if (a.0 - b.0).abs() < 1e-6 {
        // Vertical segment.
        a.0 > rx + 1.0 && a.0 < rx + rw - 1.0 && y_max > ry + 1.0 && y_min < ry + rh - 1.0
    } else if (a.1 - b.1).abs() < 1e-6 {
        // Horizontal segment.
        a.1 > ry + 1.0 && a.1 < ry + rh - 1.0 && x_max > rx + 1.0 && x_min < rx + rw - 1.0
    } else {
        // Sample interior points for diagonal segments.
        (1..16).any(|k| {
            let t = k as f64 / 16.0;
            let px = a.0 + (b.0 - a.0) * t;
            let py = a.1 + (b.1 - a.1) * t;
            px > rx + 1.0 && px < rx + rw - 1.0 && py > ry + 1.0 && py < ry + rh - 1.0
        })
    }
}

// ── #1484: Multi-system boundary separation & clean routing ──────────────────

#[test]
fn usecase_06_frames_separated_zero_crossings_and_clean_typed_scene() {
    let svg = render_svg(USECASE_06);
    let frames = parse_frames(&svg);
    assert_eq!(frames.len(), 3, "expected 3 system boundary frames in 06");

    // All sibling frames must be completely separated (>= 24px gap).
    for i in 0..frames.len() {
        for j in (i + 1)..frames.len() {
            assert!(
                !rects_overlap(&frames[i], &frames[j], 24.0),
                "frames {:?} and {:?} overlap or lack 24px separation",
                frames[i],
                frames[j]
            );
        }
    }

    // Zero proper edge crossings and all edge points inside SVG bounds.
    let edges = parse_edges(&svg);
    assert_eq!(edges.len(), 14, "expected all 14 relations in usecase/06");
    let crossings = count_edge_crossings(&edges);
    assert!(
        crossings.is_empty(),
        "usecase/06 must have 0 edge crossings, found: {crossings:?}"
    );
    let (w, h) = parse_svg_size(&svg);
    for e in &edges {
        for &(px, py) in &e.points {
            assert!(
                px >= 0.0 && px <= w && py >= 0.0 && py <= h,
                "edge {}->{} has out-of-bounds point ({px}, {py}) outside {w}x{h}",
                e.from,
                e.to
            );
        }
        // No edge segment may slice through any boundary frame's top header tab.
        for f in &frames {
            for seg in e.points.windows(2) {
                assert!(
                    !segment_intersects_rect_interior(seg[0], seg[1], f.x, f.y, f.w, 24.0),
                    "edge {}->{} crosses frame '{}' header band",
                    e.from,
                    e.to,
                    f.group
                );
            }
        }
    }

    // Typed scene geometry validation must report 0 node crossings, 0 header
    // crossings, and 0 detached labels.
    let artifacts = puml::render_source_to_artifacts(USECASE_06).expect("artifacts");
    let scene = artifacts[0].typed_scene().expect("typed scene");
    let issues = scene.validate_geometry();
    let bad: Vec<_> = issues
        .iter()
        .filter(|i| {
            matches!(
                i,
                GeometryIssue::EdgeCrossesNode { .. }
                    | GeometryIssue::EdgeCrossesGroupHeader { .. }
                    | GeometryIssue::EdgeLabelDetached { .. }
            )
        })
        .collect();
    assert!(
        bad.is_empty(),
        "usecase/06 typed scene must have 0 routing/header/label issues, got: {bad:?}"
    );
}

#[test]
fn usecase_04_sibling_boundaries_separated_and_crossing_free() {
    let svg = render_svg(USECASE_04);
    let frames = parse_frames(&svg);
    assert_eq!(
        frames.len(),
        2,
        "expected Online Store and Back Office frames"
    );
    assert!(
        !rects_overlap(&frames[0], &frames[1], 24.0),
        "usecase/04 sibling frames must not overlap: {:?} vs {:?}",
        frames[0],
        frames[1]
    );
    let edges = parse_edges(&svg);
    let crossings = count_edge_crossings(&edges);
    assert!(
        crossings.is_empty(),
        "usecase/04 must have 0 edge crossings, found: {crossings:?}"
    );
}

#[test]
fn general_four_boundaries_with_skip_edge_and_actor_inheritance() {
    let src = r#"@startuml
actor "User" as U
actor "Employee" as E
actor "Billing Clerk" as BC
actor "Auditor" as A
E <|-- BC

rectangle "Ingress" {
  usecase "Submit Form" as UC1
  usecase "Upload Docs" as UC2
}
rectangle "Auth" {
  usecase "Verify Token" as UC3
  usecase "Check Roles" as UC4
}
rectangle "Billing" {
  usecase "Charge Card" as UC5
  usecase "Issue Invoice" as UC6
}
rectangle "Audit" {
  usecase "Log Event" as UC7
  usecase "Export Trail" as UC8
}

U --> UC1
U --> UC2
E --> UC3
E --> UC4
BC --> UC5
BC --> UC6
A --> UC7
A --> UC8
UC1 ..> UC3 : validates
UC3 ..> UC5 : authorizes
UC5 ..> UC7 : records
UC2 ..> UC6 : attaches
@enduml"#;
    let svg = render_svg(src);
    let frames = parse_frames(&svg);
    assert_eq!(frames.len(), 4, "expected 4 sibling system boundary frames");
    for i in 0..frames.len() {
        for j in (i + 1)..frames.len() {
            assert!(
                !rects_overlap(&frames[i], &frames[j], 24.0),
                "4-boundary sibling frames {:?} and {:?} must not overlap",
                frames[i],
                frames[j]
            );
        }
    }
    // Verify skip edge UC2 -> UC6 does not pierce any non-endpoint ellipse.
    let edges = parse_edges(&svg);
    let ellipses = parse_ellipses(&svg);
    let skip_edge = edges
        .iter()
        .find(|e| e.from == "UC2" && e.to == "UC6")
        .expect("UC2->UC6 skip edge");
    for el in &ellipses {
        if matches!(
            el.label.as_deref(),
            Some("Upload Docs") | Some("Issue Invoice")
        ) {
            continue;
        }
        for seg in skip_edge.points.windows(2) {
            assert!(
                !segment_intersects_rect_interior(
                    seg[0],
                    seg[1],
                    el.cx - el.rx,
                    el.cy - el.ry,
                    el.rx * 2.0,
                    el.ry * 2.0
                ),
                "skip edge UC2->UC6 pierces non-endpoint ellipse {:?}",
                el.label
            );
        }
    }
}

// ── #1519: Actor generalization + system boundary routing & typography ───────

#[test]
fn usecase_05_zero_crossings_no_stray_arrow_and_ellipses_fit_labels() {
    let svg = render_svg(USECASE_05);
    let frames = parse_frames(&svg);
    assert_eq!(frames.len(), 1, "expected single E-Commerce Platform frame");
    let frame = &frames[0];

    let edges = parse_edges(&svg);
    assert_eq!(edges.len(), 15, "expected all 15 relations in usecase/05");

    // 1. Zero proper edge-edge crossings across all 15 relations.
    let crossings = count_edge_crossings(&edges);
    assert!(
        crossings.is_empty(),
        "usecase/05 must have 0 edge crossings (#1519), found: {crossings:?}"
    );

    // 2. Intra-boundary <<extend>> (UC6->UC5) and <<include>> (UC5->UC4) must stay
    //    strictly inside the E-Commerce Platform frame (never looping above actors).
    for (from, to) in [("UC6", "UC5"), ("UC5", "UC4")] {
        let edge = edges
            .iter()
            .find(|e| e.from == from && e.to == to)
            .unwrap_or_else(|| panic!("missing edge {from}->{to}"));
        for &(px, py) in &edge.points {
            assert!(
                px >= frame.x
                    && px <= frame.x + frame.w
                    && py >= frame.y
                    && py <= frame.y + frame.h,
                "intra-boundary edge {from}->{to} escapes frame at ({px}, {py}); frame={frame:?}"
            );
        }
    }

    // 3. No stray arrowhead: RU -> UC4 ("Add to Cart") must terminate ON the
    //    Add to Cart ellipse boundary, not float near the frame header.
    let ellipses = parse_ellipses(&svg);
    let add_to_cart = ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Add to Cart"))
        .expect("Add to Cart ellipse");
    let ru_uc4 = edges
        .iter()
        .find(|e| e.from == "RU" && e.to == "UC4")
        .expect("RU->UC4 edge");
    let end = *ru_uc4.points.last().expect("endpoint");
    let on_ellipse_bbox = end.0 >= add_to_cart.cx - add_to_cart.rx - 2.0
        && end.0 <= add_to_cart.cx + add_to_cart.rx + 2.0
        && end.1 >= add_to_cart.cy - add_to_cart.ry - 2.0
        && end.1 <= add_to_cart.cy + add_to_cart.ry + 2.0;
    assert!(
        on_ellipse_bbox,
        "RU->UC4 endpoint {end:?} does not attach to Add to Cart ellipse {add_to_cart:?}"
    );

    // 4. Every ellipse must comfortably enclose its display label (no overflow on
    //    "Access Priority Support" or "View Product Detail").
    for el in &ellipses {
        if let Some(lbl) = &el.label {
            let min_needed = (lbl.chars().count() as f64) * 8.0 + 24.0;
            assert!(
                el.rx * 2.0 >= min_needed,
                "ellipse for '{}' has width {} < required {}",
                lbl,
                el.rx * 2.0,
                min_needed
            );
        }
    }

    // 5. No edge may slice through the "E-Commerce Platform" header tab text.
    let tab_w = ("E-Commerce Platform".len() as f64) * 8.0 + 16.0;
    for e in &edges {
        for seg in e.points.windows(2) {
            assert!(
                !segment_intersects_rect_interior(seg[0], seg[1], frame.x, frame.y, tab_w, 24.0),
                "edge {}->{} slices through E-Commerce Platform header tab",
                e.from,
                e.to
            );
        }
    }
}

#[test]
fn general_deep_multi_branch_actor_generalization_is_planar() {
    let src = r#"@startuml
actor "Person" as P
actor "Guest" as G
actor "Member" as M
actor "Operator" as Op
actor "Gold Member" as Gold
actor "Platinum Member" as Plat

P <|-- G
P <|-- M
P <|-- Op
M <|-- Gold
M <|-- Plat

rectangle "SaaS Platform" {
  usecase "View Docs" as UC1
  usecase "Sign Up" as UC2
  usecase "Create Project" as UC3
  usecase "Export PDF" as UC4
  usecase "Priority Queue" as UC5
  usecase "Dedicated SLA" as UC6
  usecase "Monitor Cluster" as UC7
  usecase "Apply Discount" as UC8
}

P --> UC1
G --> UC2
M --> UC3
Gold --> UC4
Gold --> UC5
Plat --> UC6
Op --> UC7
UC8 .> UC4 : extends
@enduml"#;
    let svg = render_svg(src);
    let edges = parse_edges(&svg);
    let crossings = count_edge_crossings(&edges);
    assert!(
        crossings.is_empty(),
        "general 6-actor multi-branching tree must render with 0 crossings, found: {crossings:?}"
    );
}

#[test]
fn usecase_02_and_03_have_zero_crossings_and_08_keeps_proportional_ovals() {
    let svg02 = render_svg(USECASE_02);
    let c02 = count_edge_crossings(&parse_edges(&svg02));
    assert!(c02.is_empty(), "usecase/02 crossings: {c02:?}");

    let svg03 = render_svg(USECASE_03);
    let edges03 = parse_edges(&svg03);
    let c03 = count_edge_crossings(&edges03);
    assert!(c03.is_empty(), "usecase/03 crossings: {c03:?}");
    let proc_pay = parse_ellipses(&svg03)
        .into_iter()
        .find(|e| e.label.as_deref() == Some("ProcessPayment"))
        .expect("ProcessPayment ellipse");
    for e in &edges03 {
        if e.to == "UC3" {
            continue;
        }
        for seg in e.points.windows(2) {
            assert!(
                !segment_intersects_rect_interior(
                    seg[0],
                    seg[1],
                    proc_pay.cx - proc_pay.rx,
                    proc_pay.cy - proc_pay.ry,
                    proc_pay.rx * 2.0,
                    proc_pay.ry * 2.0
                ),
                "usecase/03 edge {}->{} pierces ProcessPayment",
                e.from,
                e.to
            );
        }
    }

    // Inline style tokens on 08 must NOT inflate ellipse height.
    let svg08 = render_svg(USECASE_08);
    for el in parse_ellipses(&svg08) {
        assert!(
            el.ry * 2.0 <= 52.0,
            "inline-styled ellipse {:?} inflated to height {}",
            el.label,
            el.ry * 2.0
        );
    }
}

#[test]
fn actor_stick_figure_feet_clear_actor_label_text() {
    let svg = render_svg(USECASE_05);
    let doc = Document::parse(&svg).expect("valid SVG");
    let mut head_cys = Vec::new();
    let mut texts = Vec::new();
    for node in doc.descendants() {
        if node.tag_name().name() == "circle" && node.attribute("r") == Some("6") {
            let cx: f64 = node.attribute("cx").unwrap().parse().unwrap();
            let cy: f64 = node.attribute("cy").unwrap().parse().unwrap();
            head_cys.push((cx, cy));
        } else if node.tag_name().name() == "text" {
            let x: f64 = node.attribute("x").unwrap_or("0").parse().unwrap_or(0.0);
            let y: f64 = node.attribute("y").unwrap_or("0").parse().unwrap_or(0.0);
            if let Some(t) = node.text() {
                texts.push((x, y, t.trim().to_string()));
            }
        }
    }
    assert_eq!(head_cys.len(), 4, "expected 4 actors in usecase/05");
    for (cx, head_cy) in head_cys {
        // Feet end at head_cy + 36 (hip = head_cy + 20, legs = +16).
        let feet_bottom = head_cy + 36.0;
        let label_y = texts
            .iter()
            .find(|(tx, ty, _)| (tx - cx).abs() <= 1.0 && *ty > head_cy && *ty < head_cy + 80.0)
            .map(|(_, ty, _)| *ty)
            .expect("actor label text");
        // For 13px bold font, cap height is ~10px above baseline -> require baseline >= feet + 14.
        assert!(
            label_y >= feet_bottom + 14.0,
            "actor label baseline {label_y} collides with stick-figure feet {feet_bottom}"
        );
    }
}

#[test]
fn usecase_renders_are_byte_identical_deterministic() {
    for src in [USECASE_04, USECASE_05, USECASE_06] {
        let a = render_svg(src);
        let b = render_svg(src);
        assert_eq!(a, b, "usecase rendering must be strictly deterministic");
    }
}

// ── Parser & normalizer regression checks for usecase boundaries & syntax ────

#[test]
fn parser_handles_case_insensitive_rectangle_alias_color_and_nesting() {
    let src = r#"@startuml
actor "Base User" as Base
actor "Power User" as Power
Power --|> Base

Rectangle "Identity Gateway" as IDG #AliceBlue {
  usecase "Authenticate" as Auth
  usecase "Refresh Token" as Ref
  Auth ..> Ref : includes
}

package "Operations" #HoneyDew {
  rectangle "Orders" #LightBlue {
    :Order Clerk: as Clerk
    usecase "Create Order" as Ord
  }
  rectangle "Shipping" #MistyRose {
    usecase "Dispatch Parcel" as Ship
  }
  usecase "Audit Operations" as Aud
  usecase "Close Shift" as Close
}

Base --> Auth
Power --> Ord
Power --> Ship
Power --> Aud
Ord ..> Ship : triggers
Ord ..> Aud : logs
Aud ..> Close : finalizes
@enduml"#;

    let doc = puml::parser::parse(src).expect("nested/styled usecase should parse");
    let groups_in_ast: Vec<(String, Option<String>, Option<String>)> = doc
        .statements
        .iter()
        .filter_map(|s| match &s.kind {
            StatementKind::ClassGroup {
                kind,
                label,
                fill_color,
                ..
            } => Some((kind.clone(), label.clone(), fill_color.clone())),
            _ => None,
        })
        .collect();
    assert!(
        groups_in_ast.iter().any(|(k, l, c)| {
            k == "rectangle"
                && l.as_deref() == Some("Identity Gateway")
                && c.as_deref() == Some("#AliceBlue")
        }),
        "top-level Rectangle label/color must be preserved; got {groups_in_ast:?}"
    );
    assert!(
        groups_in_ast.iter().any(|(k, l, c)| {
            k == "package"
                && l.as_deref() == Some("Operations")
                && c.as_deref() == Some("#HoneyDew")
        }),
        "top-level package fill color must be preserved; got {groups_in_ast:?}"
    );
    assert!(
        groups_in_ast.iter().any(|(k, l, c)| {
            k == "rectangle"
                && l.as_deref() == Some("Operations::Orders")
                && c.as_deref() == Some("#LightBlue")
        }),
        "nested rectangle Operations::Orders fill color must NOT be discarded; got {groups_in_ast:?}"
    );
    assert!(
        groups_in_ast.iter().any(|(k, l, c)| {
            k == "rectangle"
                && l.as_deref() == Some("Operations::Shipping")
                && c.as_deref() == Some("#MistyRose")
        }),
        "nested rectangle Operations::Shipping fill color must NOT be discarded; got {groups_in_ast:?}"
    );

    let NormalizedDocument::Family(model) =
        puml::normalize_family(doc).expect("should normalize cleanly")
    else {
        panic!("expected Family normalized document");
    };
    assert!(
        model
            .nodes
            .iter()
            .any(|n| n.name.ends_with("::Clerk") && n.kind == FamilyNodeKind::Actor),
        ":Order Clerk: inside nested rectangle must normalize to Actor kind; nodes={:?}",
        model.nodes
    );

    let artifacts = puml::render_source_to_artifacts(src).expect("nested artifacts");
    let svg = &artifacts[0].svg;
    let scene = artifacts[0].typed_scene().expect("typed scene");

    let frames = parse_frames(svg);
    let idg = frames
        .iter()
        .find(|f| f.group == "Identity Gateway")
        .expect("Identity Gateway frame missing");
    let ops = frames
        .iter()
        .find(|f| f.group == "Operations")
        .expect("Operations frame missing");
    let orders = frames
        .iter()
        .find(|f| f.group == "Operations::Orders")
        .expect("nested Operations::Orders frame");
    let shipping = frames
        .iter()
        .find(|f| f.group == "Operations::Shipping")
        .expect("nested Operations::Shipping frame");

    // Verify top-level AND nested fill colors rendered cleanly in SVG.
    assert_eq!(
        idg.fill, "#f0f8ff",
        "Identity Gateway fill should be AliceBlue"
    );
    assert_eq!(ops.fill, "#f0fff0", "Operations fill should be HoneyDew");
    assert_eq!(
        orders.fill, "#add8e6",
        "nested Orders fill should be LightBlue"
    );
    assert_eq!(
        shipping.fill, "#ffe4e1",
        "nested Shipping fill should be MistyRose"
    );
    assert!(
        !svg.contains(">package Orders<") && !svg.contains(">package Shipping<"),
        "nested rectangle frames must render without 'package ' prefix"
    );

    // Sibling frames disjoint, nested children strictly inside parent.
    assert!(
        !rects_overlap(idg, ops, 24.0),
        "top-level frames IDG and Operations must not overlap: {idg:?} vs {ops:?}"
    );
    assert!(
        !rects_overlap(orders, shipping, 12.0),
        "nested sibling frames Orders and Shipping must not overlap: {orders:?} vs {shipping:?}"
    );
    assert!(
        frame_encloses(ops, orders, 10.0) && frame_encloses(ops, shipping, 10.0),
        "Operations {ops:?} must enclose both Orders {orders:?} and Shipping {shipping:?}"
    );

    // Direct parent members (`Audit Operations`, `Close Shift`) must have distinct
    // non-overlapping positions inside `Operations` and strictly below both children.
    let ellipses = parse_ellipses(svg);
    let aud = ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Audit Operations"))
        .expect("Audit Operations ellipse");
    let close = ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Close Shift"))
        .expect("Close Shift ellipse");
    assert!(
        (aud.cx - close.cx).abs() > 1.0 || (aud.cy - close.cy).abs() > aud.ry + close.ry,
        "direct parent members Aud {aud:?} and Close {close:?} must not stack or overlap"
    );
    assert!(
        ellipse_inside_frame(aud, ops) && ellipse_inside_frame(close, ops),
        "direct parent members must lie strictly inside Operations {ops:?}: aud={aud:?}, close={close:?}"
    );
    assert!(
        ellipse_outside_frame(aud, orders)
            && ellipse_outside_frame(aud, shipping)
            && ellipse_outside_frame(close, orders)
            && ellipse_outside_frame(close, shipping),
        "direct parent members must lie outside both child frames Orders & Shipping"
    );
    let tallest_child_bottom = (orders.y + orders.h).max(shipping.y + shipping.h);
    assert!(
        aud.cy - aud.ry >= tallest_child_bottom + 12.0
            && close.cy - close.ry >= tallest_child_bottom + 12.0,
        "direct parent members must sit below tallest child bottom {tallest_child_bottom}: aud={aud:?}, close={close:?}"
    );

    // Edges touching nested and direct members must all be routed cleanly inside bounds.
    let edges = parse_edges(svg);
    for (from, to) in [
        ("Ord", "Ship"),
        ("Ord", "Aud"),
        ("Aud", "Close"),
        ("Power", "Aud"),
    ] {
        let e = edges
            .iter()
            .find(|e| e.from == from && e.to == to)
            .unwrap_or_else(|| panic!("missing routed edge {from}->{to}"));
        assert!(
            e.points.len() >= 2,
            "edge {from}->{to} must have routed points"
        );
    }
    assert_no_stroke_through_edge_labels("nested_direct_and_colors", svg);

    // Typed RenderScene must contain EVERY declared node (no missing positions!)
    // and match rendered SVG geometry for both direct members and all frames.
    for node in &model.nodes {
        let key = node.alias.as_deref().unwrap_or(node.name.as_str());
        assert!(
            scene.nodes.contains_key(key),
            "typed scene omitted node '{key}'; scene.nodes={:?}",
            scene.nodes.keys().collect::<Vec<_>>()
        );
    }
    let s_aud = &scene.nodes["Operations::Aud"].node_box.bounds;
    let s_close = &scene.nodes["Operations::Close"].node_box.bounds;
    assert!(
        (s_aud.center().x - aud.cx).abs() <= 1.5 && (s_aud.center().y - aud.cy).abs() <= 1.5,
        "typed scene Aud {s_aud:?} must match SVG ellipse {aud:?}"
    );
    assert!(
        (s_close.center().x - close.cx).abs() <= 1.5
            && (s_close.center().y - close.cy).abs() <= 1.5,
        "typed scene Close {s_close:?} must match SVG ellipse {close:?}"
    );
    for f in [idg, ops, orders, shipping] {
        let sg = scene
            .groups
            .get(&f.group)
            .unwrap_or_else(|| panic!("typed scene missing group '{}'", f.group));
        assert!(
            (sg.frame.bounds.origin.x - f.x).abs() <= 1.5
                && (sg.frame.bounds.origin.y - f.y).abs() <= 1.5
                && (sg.frame.bounds.size.width - f.w).abs() <= 1.5
                && (sg.frame.bounds.size.height - f.h).abs() <= 1.5,
            "typed scene group '{}' {:?} does not match SVG frame {f:?}",
            f.group,
            sg.frame.bounds
        );
    }

    assert!(
        !svg.contains("as IDG") && !svg.contains("#AliceBlue{"),
        "raw alias/color syntax must not appear in SVG text"
    );
}

#[test]
fn nested_three_levels_single_child_long_header_and_direct_members() {
    // 1. Three-level nesting with direct parent members at BOTH depth 0 and depth 1
    //    and distinct inline fill colors on every frame.
    let src_3lvl = r#"@startuml
actor "Exec" as Exec
actor "Ops Lead" as Lead
Exec <|-- Lead

package "Enterprise" #Ivory {
  rectangle "Operations" #HoneyDew {
    rectangle "Orders" #AliceBlue {
      usecase "Create Order" as Ord
    }
    rectangle "Shipping" #MistyRose {
      usecase "Dispatch Parcel" as Ship
    }
    usecase "Reconcile Daily" as Recon
  }
  rectangle "Compliance" #LightYellow {
    usecase "Verify Policy" as Pol
  }
  usecase "Executive Dashboard" as Dash
  usecase "Annual Archive" as Arch
}

Exec --> Dash
Lead --> Ord
Lead --> Ship
Lead --> Recon
Ord ..> Ship : triggers
Recon ..> Pol : audits
Dash ..> Arch : exports
@enduml"#;
    let artifacts = puml::render_source_to_artifacts(src_3lvl).expect("3-level nested render");
    let svg = &artifacts[0].svg;
    let scene = artifacts[0].typed_scene().expect("3-level typed scene");
    let frames = parse_frames(svg);
    let ent = frames
        .iter()
        .find(|f| f.group == "Enterprise")
        .expect("Enterprise");
    let ops = frames
        .iter()
        .find(|f| f.group == "Enterprise::Operations")
        .expect("Enterprise::Operations");
    let comp = frames
        .iter()
        .find(|f| f.group == "Enterprise::Compliance")
        .expect("Enterprise::Compliance");
    let orders = frames
        .iter()
        .find(|f| f.group == "Enterprise::Operations::Orders")
        .expect("Orders");
    let shipping = frames
        .iter()
        .find(|f| f.group == "Enterprise::Operations::Shipping")
        .expect("Shipping");

    assert_eq!(ent.fill, "#fffff0");
    assert_eq!(ops.fill, "#f0fff0");
    assert_eq!(comp.fill, "#ffffe0");
    assert_eq!(orders.fill, "#f0f8ff");
    assert_eq!(shipping.fill, "#ffe4e1");

    assert!(
        !rects_overlap(ops, comp, 12.0),
        "depth-1 siblings overlap: {ops:?} vs {comp:?}"
    );
    assert!(
        !rects_overlap(orders, shipping, 12.0),
        "depth-2 siblings overlap: {orders:?} vs {shipping:?}"
    );
    assert!(
        frame_encloses(ent, ops, 10.0) && frame_encloses(ent, comp, 10.0),
        "Enterprise must enclose depth-1 children"
    );
    assert!(
        frame_encloses(ops, orders, 10.0) && frame_encloses(ops, shipping, 10.0),
        "Operations must enclose depth-2 children"
    );

    let ellipses = parse_ellipses(svg);
    let recon = ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Reconcile Daily"))
        .expect("Reconcile Daily");
    let dash = ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Executive Dashboard"))
        .expect("Executive Dashboard");
    let arch = ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Annual Archive"))
        .expect("Annual Archive");
    assert!(
        ellipse_inside_frame(recon, ops)
            && ellipse_outside_frame(recon, orders)
            && ellipse_outside_frame(recon, shipping),
        "depth-1 direct member Recon must sit inside Operations and outside depth-2 children"
    );
    assert!(
        ellipse_inside_frame(dash, ent)
            && ellipse_inside_frame(arch, ent)
            && ellipse_outside_frame(dash, ops)
            && ellipse_outside_frame(dash, comp)
            && ellipse_outside_frame(arch, ops)
            && ellipse_outside_frame(arch, comp),
        "depth-0 direct members Dash/Arch must sit inside Enterprise and outside depth-1 children"
    );
    assert!(
        arch.cy - arch.ry > dash.cy + dash.ry,
        "Dash and Arch must have distinct non-overlapping vertical positions"
    );
    for id in [
        "Exec",
        "Lead",
        "Enterprise::Operations::Orders::Ord",
        "Enterprise::Operations::Shipping::Ship",
        "Enterprise::Operations::Recon",
        "Enterprise::Compliance::Pol",
        "Enterprise::Dash",
        "Enterprise::Arch",
    ] {
        assert!(
            scene.nodes.contains_key(id),
            "3-level typed scene missing node '{id}'"
        );
    }
    assert_no_stroke_through_edge_labels("nested_three_levels", svg);

    // 2. Single nested child with a long header title wider than its node + direct parent members.
    let src_single_child = r#"@startuml
actor "Operator" as Op

package "Platform" #AliceBlue {
  rectangle "Authentication Service Long Title" #LightYellow {
    usecase "Login" as L
  }
  usecase "Health Check" as HC
  usecase "Emit Metrics" as EM
}

Op --> L
Op --> HC
L ..> HC : reports
HC ..> EM : records
@enduml"#;
    let svg_sc = render_svg(src_single_child);
    let sc_frames = parse_frames(&svg_sc);
    let plat = sc_frames
        .iter()
        .find(|f| f.group == "Platform")
        .expect("Platform frame");
    let auth_svc = sc_frames
        .iter()
        .find(|f| f.group == "Platform::Authentication Service Long Title")
        .expect("single nested child frame");
    assert!(
        frame_encloses(plat, auth_svc, 10.0),
        "parent Platform {plat:?} must strictly enclose wide-header child {auth_svc:?}"
    );
    let sc_ellipses = parse_ellipses(&svg_sc);
    let hc = sc_ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Health Check"))
        .expect("Health Check");
    let em = sc_ellipses
        .iter()
        .find(|e| e.label.as_deref() == Some("Emit Metrics"))
        .expect("Emit Metrics");
    assert!(
        ellipse_inside_frame(hc, plat)
            && ellipse_inside_frame(em, plat)
            && ellipse_outside_frame(hc, auth_svc)
            && ellipse_outside_frame(em, auth_svc)
            && em.cy - em.ry > hc.cy + hc.ry,
        "direct members HC and EM must stack cleanly inside Platform and below single child"
    );
    assert_no_stroke_through_edge_labels("nested_single_child_direct", &svg_sc);
}

#[test]
fn all_eight_usecase_examples_avoid_stroke_through_labels_and_missing_scene_nodes() {
    let examples = [
        ("01_basic", USECASE_01),
        ("02_with_actors", USECASE_02),
        ("03_extends_includes", USECASE_03),
        ("04_with_packages", USECASE_04),
        ("05_actor_generalization_system_boundary", USECASE_05),
        ("06_multi_system_boundary", USECASE_06),
        ("07_business_variants", USECASE_07),
        ("08_inline_element_style", USECASE_08),
    ];
    for (name, src) in examples {
        let doc = puml::parser::parse(src).expect("example should parse");
        let NormalizedDocument::Family(model) =
            puml::normalize_family(doc).expect("example should normalize")
        else {
            panic!("{name}: expected Family document");
        };
        let artifacts = puml::render_source_to_artifacts(src).expect("example should render");
        let svg = &artifacts[0].svg;
        let scene = artifacts[0].typed_scene().expect("typed scene");

        // Every declared node must appear in typed scene (zero missing layout).
        for node in &model.nodes {
            let key = node.alias.as_deref().unwrap_or(node.name.as_str());
            assert!(
                scene.nodes.contains_key(key),
                "{name}: typed scene omitted node '{key}'"
            );
        }

        // Zero strokes through any edge label (specifically protects 04 `depends`
        // and 06 `triggers`, plus all vertical/horizontal labels across 01..08).
        assert_no_stroke_through_edge_labels(name, svg);

        // No edge label may overlap any ellipse or group frame header band.
        let labels = parse_edge_labels(svg);
        let ellipses = parse_ellipses(svg);
        let frames = parse_frames(svg);
        for lbl in &labels {
            let half_w = (lbl.text.chars().count() as f64) * 3.5;
            let x0 = lbl.x - half_w;
            let x1 = lbl.x + half_w;
            let y0 = lbl.y - 10.0;
            let y1 = lbl.y + 2.0;
            for el in &ellipses {
                let hit = x1 > el.cx - el.rx
                    && x0 < el.cx + el.rx
                    && y1 > el.cy - el.ry
                    && y0 < el.cy + el.ry;
                assert!(
                    !hit,
                    "{name}: edge label '{}' overlaps ellipse {:?}",
                    lbl.text, el.label
                );
            }
            for f in &frames {
                let hit = x1 > f.x && x0 < f.x + f.w && y1 > f.y && y0 < f.y + 24.0;
                assert!(
                    !hit,
                    "{name}: edge label '{}' overlaps frame '{}' header tab",
                    lbl.text, f.group
                );
            }
        }
    }
}

#[test]
fn parser_unquoted_rectangle_with_alias_and_color_strips_modifiers() {
    let src = r#"@startuml
actor User
rectangle BillingSvc as BS #LightYellow {
  usecase "Pay Invoice" as Pay
}
User --> Pay
@enduml"#;
    let doc = puml::parser::parse(src).expect("unquoted rectangle should parse");
    let group = doc
        .statements
        .iter()
        .find_map(|s| match &s.kind {
            StatementKind::ClassGroup {
                kind,
                label,
                fill_color,
                ..
            } if kind == "rectangle" => Some((label.clone(), fill_color.clone())),
            _ => None,
        })
        .expect("rectangle group");
    assert_eq!(group.0.as_deref(), Some("BillingSvc"));
    assert_eq!(group.1.as_deref(), Some("#LightYellow"));
}
