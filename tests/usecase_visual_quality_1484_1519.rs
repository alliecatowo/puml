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

const USECASE_02: &str = include_str!("../docs/examples/usecase/02_with_actors.puml");
const USECASE_03: &str = include_str!("../docs/examples/usecase/03_extends_includes.puml");
const USECASE_04: &str = include_str!("../docs/examples/usecase/04_with_packages.puml");
const USECASE_05: &str =
    include_str!("../docs/examples/usecase/05_actor_generalization_system_boundary.puml");
const USECASE_06: &str = include_str!("../docs/examples/usecase/06_multi_system_boundary.puml");
const USECASE_08: &str = include_str!("../docs/examples/usecase/08_inline_element_style.puml");

#[derive(Debug, Clone)]
struct FrameRect {
    group: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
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
            frames.push(FrameRect { group, x, y, w, h });
        }
    }
    frames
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

package "Operations" {
  rectangle "Orders" {
    :Order Clerk: as Clerk
    usecase "Create Order" as Ord
  }
  rectangle "Shipping" {
    usecase "Dispatch Parcel" as Ship
  }
}

Base --> Auth
Power --> Ord
Power --> Ship
Ord ..> Ship : triggers
@enduml"#;

    let doc = puml::parser::parse(src).expect("nested/styled usecase should parse");
    let rect_group = doc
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
        .expect("Rectangle block should parse as ClassGroup");
    assert_eq!(
        rect_group.0.as_deref(),
        Some("Identity Gateway"),
        "rectangle alias/color must not leak into display label"
    );
    assert_eq!(
        rect_group.1.as_deref(),
        Some("#AliceBlue"),
        "rectangle inline fill color must be preserved"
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

    let svg = render_svg(src);
    let frames = parse_frames(&svg);
    assert!(
        frames.iter().any(|f| f.group == "Identity Gateway"),
        "Identity Gateway frame missing"
    );
    let orders = frames
        .iter()
        .find(|f| f.group == "Operations::Orders")
        .expect("nested Operations::Orders frame");
    let shipping = frames
        .iter()
        .find(|f| f.group == "Operations::Shipping")
        .expect("nested Operations::Shipping frame");
    assert!(
        !rects_overlap(orders, shipping, 12.0),
        "nested sibling frames Orders and Shipping must not overlap: {orders:?} vs {shipping:?}"
    );
    assert!(
        !svg.contains("as IDG") && !svg.contains("#AliceBlue{"),
        "raw alias/color syntax must not appear in SVG text"
    );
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
