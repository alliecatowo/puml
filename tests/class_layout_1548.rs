//! Regression tests for #1548: class diagram inline `as <alias> extends`
//! heritage parsing, balanced multi-row rank packing, per-node width sizing,
//! orthogonal cross-rank edge port preservation, and readable edge labels.

use puml::model::FamilyNodeKind;
use puml::render::validate;
use puml::NormalizedDocument;
use roxmltree::Document;
use std::collections::BTreeSet;

fn render_svg(src: &str) -> String {
    puml::render_source_to_svg(src).expect("class diagram should render")
}

#[derive(Debug, Clone)]
struct RectBox {
    id: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl RectBox {
    fn right(&self) -> i32 {
        self.x + self.w
    }
    fn bottom(&self) -> i32 {
        self.y + self.h
    }
    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

fn parse_svg_dimensions(doc: &Document<'_>) -> (i32, i32) {
    let root = doc.root_element();
    let w = root
        .attribute("width")
        .expect("svg width")
        .parse::<i32>()
        .expect("numeric svg width");
    let h = root
        .attribute("height")
        .expect("svg height")
        .parse::<i32>()
        .expect("numeric svg height");
    (w, h)
}

fn parse_class_nodes(doc: &Document<'_>) -> Vec<RectBox> {
    doc.descendants()
        .filter(|n| {
            n.has_tag_name("rect")
                && n.attribute("class")
                    .is_some_and(|c| c.contains("uml-node") && c.contains("uml-class"))
        })
        .map(|n| RectBox {
            id: n.attribute("data-uml-id").unwrap_or_default().to_string(),
            x: n.attribute("x").unwrap().parse().unwrap(),
            y: n.attribute("y").unwrap().parse().unwrap(),
            w: n.attribute("width").unwrap().parse().unwrap(),
            h: n.attribute("height").unwrap().parse().unwrap(),
        })
        .collect()
}

fn parse_polyline_points(points: &str) -> Vec<(i32, i32)> {
    points
        .split_whitespace()
        .filter_map(|pair| {
            let (x, y) = pair.split_once(',')?;
            Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?))
        })
        .collect()
}

fn assert_no_node_overlaps(nodes: &[RectBox]) {
    for (i, a) in nodes.iter().enumerate() {
        for b in &nodes[i + 1..] {
            assert!(
                !a.overlaps(b),
                "class boxes `{}` ({a:?}) and `{}` ({b:?}) must not overlap",
                a.id,
                b.id
            );
        }
    }
}

fn assert_all_polylines_orthogonal(doc: &Document<'_>) {
    let mut rel_count = 0usize;
    for node in doc.descendants() {
        if node.has_tag_name("polyline")
            && node
                .attribute("class")
                .is_some_and(|c| c.contains("uml-relation"))
        {
            rel_count += 1;
            let pts = parse_polyline_points(node.attribute("points").unwrap_or_default());
            assert!(
                pts.len() >= 2,
                "relation {:?}->{:?} should have >= 2 points",
                node.attribute("data-uml-from"),
                node.attribute("data-uml-to")
            );
            for seg in pts.windows(2) {
                assert!(
                    seg[0].0 == seg[1].0 || seg[0].1 == seg[1].1,
                    "relation {:?}->{:?} has non-orthogonal diagonal segment {:?}->{:?} in points {:?}",
                    node.attribute("data-uml-from"),
                    node.attribute("data-uml-to"),
                    seg[0],
                    seg[1],
                    pts
                );
            }
        }
    }
    assert!(rel_count > 0, "expected at least one relation polyline");
}

#[test]
fn class_31_generic_types_parses_inline_extends_with_aliases_and_preserves_all_relations() {
    let src = include_str!("../docs/examples/class/31_generic_types_container.puml");
    let parsed = puml::parser::parse(src).expect("parse 31_generic_types_container");
    let NormalizedDocument::Family(family) =
        puml::normalize_family(parsed).expect("normalize 31_generic_types_container")
    else {
        panic!("expected Family document");
    };

    assert_eq!(family.nodes.len(), 7, "all 7 classes must be preserved");
    let aliases: BTreeSet<&str> = family
        .nodes
        .iter()
        .filter_map(|n| n.alias.as_deref())
        .collect();
    for expected in ["Col", "AL", "LL", "Node", "MapKV", "HM", "Opt"] {
        assert!(
            aliases.contains(expected),
            "expected clean alias `{expected}`, got {aliases:?}"
        );
    }

    assert_eq!(
        family.relations.len(),
        5,
        "all 3 inline extends + 2 explicit relations must be present: {:?}",
        family.relations
    );
    let has_rel = |from: &str, to: &str, arrow: &str| {
        family
            .relations
            .iter()
            .any(|r| r.from == from && r.to == to && r.arrow.as_str() == arrow)
    };
    assert!(has_rel("Col", "AL", "<|--"), "missing Col <|-- AL");
    assert!(has_rel("Col", "LL", "<|--"), "missing Col <|-- LL");
    assert!(has_rel("MapKV", "HM", "<|--"), "missing MapKV <|-- HM");
    assert!(has_rel("LL", "Node", "-->"), "missing LL --> Node");
    assert!(has_rel("AL", "Opt", "..>"), "missing AL ..> Opt");
}

#[test]
fn class_31_generic_types_multi_row_hierarchy_aspect_and_clean_routing() {
    let src = include_str!("../docs/examples/class/31_generic_types_container.puml");
    let artifacts = puml::render_source_to_artifacts(src).expect("render artifact");
    let artifact = &artifacts[0];
    let svg = &artifact.svg;
    let doc = Document::parse(svg).expect("valid SVG");

    let (w, h) = parse_svg_dimensions(&doc);
    let aspect = w as f64 / h as f64;
    assert!(
        w <= 1400 && h >= 450 && aspect <= 2.5,
        "expected compact multi-row hierarchy for class/31, got {w}x{h} (aspect={aspect:.2})"
    );

    let nodes = parse_class_nodes(&doc);
    assert_eq!(nodes.len(), 7);
    assert_no_node_overlaps(&nodes);

    let by_id = |id: &str| -> &RectBox {
        nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap_or_else(|| panic!("missing class node `{id}`"))
    };

    // Three clean hierarchical ranks: {Col, MapKV} -> {AL, LL, HM} -> {Opt, Node}.
    assert!(by_id("Col").bottom() < by_id("AL").y);
    assert!(by_id("Col").bottom() < by_id("LL").y);
    assert!(by_id("MapKV").bottom() < by_id("HM").y);
    assert!(by_id("AL").bottom() < by_id("Opt").y);
    assert!(by_id("LL").bottom() < by_id("Node").y);

    // Per-node width sizing: compact Node<T> should not be stretched to Optional<T>'s width.
    assert!(
        by_id("Node").w < by_id("Opt").w,
        "Node<T> width ({}) should be narrower than Optional<T> width ({})",
        by_id("Node").w,
        by_id("Opt").w
    );

    // Every relation polyline must remain strictly orthogonal (no diagonal stub corruption).
    assert_all_polylines_orthogonal(&doc);
    let rel_count = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("polyline")
                && n.attribute("class")
                    .is_some_and(|c| c.contains("uml-relation"))
        })
        .count();
    assert_eq!(rel_count, 5, "all 5 relations must be emitted as polylines");

    // Both edge labels must sit between rank 1 and rank 2 and never overlap any class box.
    for label_text in ["contains", "returns (nullable)"] {
        let label_el = doc
            .descendants()
            .find(|n| {
                n.has_tag_name("text")
                    && n.attribute("class")
                        .is_some_and(|c| c.contains("uml-edge-label"))
                    && n.text() == Some(label_text)
            })
            .unwrap_or_else(|| panic!("missing edge label `{label_text}`"));
        let lx: i32 = label_el.attribute("x").unwrap().parse().unwrap();
        let ly: i32 = label_el.attribute("y").unwrap().parse().unwrap();
        let rank1_bottom = by_id("AL").bottom().max(by_id("LL").bottom());
        let rank2_top = by_id("Opt").y.min(by_id("Node").y);
        assert!(
            ly > rank1_bottom && ly < rank2_top,
            "edge label `{label_text}` at ({lx},{ly}) should sit in the rank 1..2 gap ({rank1_bottom}..{rank2_top})"
        );
        let half_w = (label_text.chars().count() as i32) * 3;
        let label_box = RectBox {
            id: label_text.to_string(),
            x: lx - half_w,
            y: ly - 11,
            w: half_w * 2,
            h: 13,
        };
        for node in &nodes {
            assert!(
                !label_box.overlaps(node),
                "edge label `{label_text}` ({label_box:?}) overlaps class `{}` ({node:?})",
                node.id
            );
        }
    }

    // Typed scene geometry validation must report zero issues.
    let typed_issues = artifact
        .typed_scene()
        .expect("class artifact should attach typed scene")
        .validate_geometry();
    assert!(
        typed_issues.is_empty(),
        "class/31 typed scene should have zero geometry issues, got: {typed_issues:?}"
    );
    let metrics = validate::collect_quality_metrics(svg);
    assert!(
        metrics.aspect_ratio <= 2.5,
        "quality metrics aspect ratio should stay compact, got {:.2}",
        metrics.aspect_ratio
    );
}

#[test]
fn class_parser_handles_alias_with_extends_implements_and_quoted_as() {
    let src = r#"@startuml
interface "List<T>" as ListT
interface RandomAccess
abstract class "BaseList<T>" as Base
class "FastList as Buffer" as FL extends Base implements ListT, RandomAccess {
  +size(): int
}
@enduml
"#;
    let parsed = puml::parser::parse(src).expect("parse ok");
    let NormalizedDocument::Family(family) = puml::normalize_family(parsed).expect("normalize ok")
    else {
        panic!("expected Family document");
    };

    let fl = family
        .nodes
        .iter()
        .find(|n| n.alias.as_deref() == Some("FL"))
        .expect("FL alias should be preserved without heritage suffix");
    assert_eq!(fl.kind, FamilyNodeKind::Class);
    assert_eq!(fl.name, "FastList as Buffer");

    assert!(family
        .relations
        .iter()
        .any(|r| r.from == "Base" && r.to == "FL" && r.arrow.as_str() == "<|--"));
    assert!(family
        .relations
        .iter()
        .any(|r| r.from == "ListT" && r.to == "FL" && r.arrow.as_str() == "<|.."));
    assert!(family
        .relations
        .iter()
        .any(|r| r.from == "RandomAccess" && r.to == "FL" && r.arrow.as_str() == "<|.."));
}

#[test]
fn wide_disconnected_class_diagram_packs_into_balanced_multi_rows() {
    let src = r#"@startuml
title Wide Disconnected Domain Entities
class Customer {
  +id: UUID
  +email: String
  +verify(): bool
}
class Order {
  +id: UUID
  +totalCents: int
  +submit(): void
}
class Invoice {
  +number: String
  +dueDate: Date
  +markPaid(): void
}
class Shipment {
  +carrier: String
  +trackingNo: String
  +dispatch(): void
}
class Product {
  +sku: String
  +priceCents: int
  +inStock(): bool
}
class Warehouse {
  +code: String
  +region: String
  +reserve(sku: String): bool
}
class AuditLog {
  +timestamp: Instant
  +actor: String
  +record(event: String): void
}
@enduml
"#;
    let svg = render_svg(src);
    let doc = Document::parse(&svg).expect("valid SVG");
    let (w, h) = parse_svg_dimensions(&doc);
    let aspect = w as f64 / h as f64;
    let nodes = parse_class_nodes(&doc);
    assert_eq!(nodes.len(), 7);
    assert_no_node_overlaps(&nodes);

    let mut row_counts = std::collections::BTreeMap::<i32, usize>::new();
    for n in &nodes {
        *row_counts.entry(n.y).or_insert(0) += 1;
    }
    assert!(
        row_counts.len() >= 2,
        "7 disconnected classes should wrap into >= 2 rows, got y-distribution {row_counts:?}"
    );
    assert!(
        row_counts.values().all(|&c| c >= 2),
        "wrapped rows should be balanced without a single-node orphan row, got {row_counts:?}"
    );
    assert!(
        w <= 1250 && aspect <= 3.5,
        "wrapped 7-class layout should stay compact, got {w}x{h} (aspect={aspect:.2})"
    );
}

#[test]
fn wide_single_rank_inheritance_fanout_wraps_cleanly() {
    let src = r#"@startuml
abstract class "EventHandler<T>" as Handler {
  +handle(event: T): void
}
class "OrderCreatedHandler" as H1 extends Handler {
  +handle(event: OrderCreated): void
}
class "OrderPaidHandler" as H2 extends Handler {
  +handle(event: OrderPaid): void
}
class "OrderShippedHandler" as H3 extends Handler {
  +handle(event: OrderShipped): void
}
class "OrderCancelledHandler" as H4 extends Handler {
  +handle(event: OrderCancelled): void
}
class "RefundIssuedHandler" as H5 extends Handler {
  +handle(event: RefundIssued): void
}
class "InventoryLowHandler" as H6 extends Handler {
  +handle(event: InventoryLow): void
}
@enduml
"#;
    let svg = render_svg(src);
    let doc = Document::parse(&svg).expect("valid SVG");
    let (w, h) = parse_svg_dimensions(&doc);
    let nodes = parse_class_nodes(&doc);
    assert_eq!(nodes.len(), 7);
    assert_no_node_overlaps(&nodes);

    let ys: BTreeSet<i32> = nodes.iter().map(|n| n.y).collect();
    assert!(
        ys.len() >= 3,
        "Handler + 6 wide subclasses should wrap into >= 3 visual rows, got y levels {ys:?}"
    );
    assert!(
        w <= 1300,
        "wrapped inheritance fanout width should stay <= 1300px, got {w}x{h}"
    );
    assert_all_polylines_orthogonal(&doc);
}

#[test]
fn nested_class_packages_stack_vertically_with_orthogonal_edges() {
    let src = include_str!("../docs/examples/class/14_nested_packages.puml");
    let svg = render_svg(src);
    let doc = Document::parse(&svg).expect("valid SVG");
    let (w, h) = parse_svg_dimensions(&doc);
    let aspect = w as f64 / h as f64;

    assert!(
        w <= 1750 && aspect <= 5.0,
        "14_nested_packages should stack vertically instead of 2474x350 (7.07:1) strip, got {w}x{h} (aspect={aspect:.2})"
    );
    assert_all_polylines_orthogonal(&doc);

    let find_frame = |group: &str| -> RectBox {
        let el = doc
            .descendants()
            .find(|n| {
                n.has_tag_name("rect")
                    && n.attribute("class")
                        .is_some_and(|c| c.contains("uml-group-frame"))
                    && n.attribute("data-uml-group") == Some(group)
            })
            .unwrap_or_else(|| panic!("missing group frame `{group}`"));
        RectBox {
            id: group.to_string(),
            x: el.attribute("x").unwrap().parse().unwrap(),
            y: el.attribute("y").unwrap().parse().unwrap(),
            w: el.attribute("width").unwrap().parse().unwrap(),
            h: el.attribute("height").unwrap().parse().unwrap(),
        }
    };
    let repo = find_frame("repository");
    let service = find_frame("service");
    let domain = find_frame("domain");
    assert!(
        !repo.overlaps(&service) && !repo.overlaps(&domain) && !service.overlaps(&domain),
        "package frames must not overlap: repo={repo:?}, service={service:?}, domain={domain:?}"
    );
    assert!(
        domain.y >= repo.bottom() && domain.y >= service.bottom(),
        "downstream domain package ({domain:?}) should stack below repository ({repo:?}) and service ({service:?})"
    );
}

#[test]
fn auto_divider_clears_first_method_visibility_glyph() {
    let src = include_str!("../docs/examples/class/31_generic_types_container.puml");
    let svg = render_svg(src);
    let doc = Document::parse(&svg).expect("valid SVG");
    let nodes = parse_class_nodes(&doc);

    // Every horizontal member divider inside a class box must sit above the
    // visibility circles below it (no line slicing through a glyph circle).
    let lines: Vec<(i32, i32, i32)> = doc
        .descendants()
        .filter(|n| n.has_tag_name("line"))
        .filter_map(|n| {
            let x1: i32 = n.attribute("x1")?.parse().ok()?;
            let y1: i32 = n.attribute("y1")?.parse().ok()?;
            let x2: i32 = n.attribute("x2")?.parse().ok()?;
            let y2: i32 = n.attribute("y2")?.parse().ok()?;
            (y1 == y2).then_some((x1, x2, y1))
        })
        .collect();
    let glyphs: Vec<(i32, i32, i32)> = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("circle")
                && n.attribute("class")
                    .is_some_and(|c| c.contains("uml-vis-glyph"))
        })
        .filter_map(|n| {
            Some((
                n.attribute("cx")?.parse().ok()?,
                n.attribute("cy")?.parse().ok()?,
                n.attribute("r")?.parse().ok()?,
            ))
        })
        .collect();

    assert!(!glyphs.is_empty());
    for node in &nodes {
        for &(lx1, lx2, ly) in &lines {
            if lx1 == node.x && lx2 == node.right() && ly > node.y && ly < node.bottom() {
                for &(cx, cy, r) in &glyphs {
                    if cx >= node.x && cx <= node.right() && cy > node.y && cy < node.bottom() {
                        assert!(
                            ly < cy - r || ly > cy + r,
                            "divider line y={ly} in `{}` intersects visibility glyph cy={cy} r={r}",
                            node.id
                        );
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct RelationGeom {
    from: String,
    to: String,
    pts: Vec<(i32, i32)>,
    marker_start: String,
    marker_end: String,
}

#[derive(Debug, Clone)]
struct TextGeom {
    text: String,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
}

impl TextGeom {
    fn overlaps_rect(&self, r: &RectBox) -> bool {
        self.x1 < r.right() && self.x2 > r.x && self.y1 < r.bottom() && self.y2 > r.y
    }

    fn overlaps_text(&self, other: &Self) -> bool {
        self.x1 < other.x2 && self.x2 > other.x1 && self.y1 < other.y2 && self.y2 > other.y1
    }
}

fn parse_visible_relations(doc: &Document<'_>) -> Vec<RelationGeom> {
    let mut out = Vec::new();
    for node in doc.descendants() {
        let is_rel = node
            .attribute("class")
            .is_some_and(|c| c.contains("uml-relation"))
            && node.attribute("visibility") != Some("hidden");
        if !is_rel {
            continue;
        }
        let pts = if node.has_tag_name("polyline") {
            parse_polyline_points(node.attribute("points").unwrap_or_default())
        } else if node.has_tag_name("line") {
            let Some(x1) = node.attribute("x1").and_then(|v| v.parse::<i32>().ok()) else {
                continue;
            };
            let Some(y1) = node.attribute("y1").and_then(|v| v.parse::<i32>().ok()) else {
                continue;
            };
            let Some(x2) = node.attribute("x2").and_then(|v| v.parse::<i32>().ok()) else {
                continue;
            };
            let Some(y2) = node.attribute("y2").and_then(|v| v.parse::<i32>().ok()) else {
                continue;
            };
            vec![(x1, y1), (x2, y2)]
        } else {
            continue;
        };
        if pts.len() >= 2 {
            out.push(RelationGeom {
                from: node
                    .attribute("data-uml-from")
                    .unwrap_or_default()
                    .to_string(),
                to: node
                    .attribute("data-uml-to")
                    .unwrap_or_default()
                    .to_string(),
                pts,
                marker_start: node
                    .attribute("marker-start")
                    .unwrap_or_default()
                    .to_string(),
                marker_end: node.attribute("marker-end").unwrap_or_default().to_string(),
            });
        }
    }
    out
}

fn parse_relation_texts(doc: &Document<'_>) -> Vec<TextGeom> {
    let mut out = Vec::new();
    let mut seen_defs = false;
    for child in doc.root_element().children().filter(|n| n.is_element()) {
        if child.has_tag_name("defs") {
            seen_defs = true;
            continue;
        }
        if !seen_defs {
            continue;
        }
        if child.has_tag_name("rect") {
            let is_bg = child.attribute("width").is_some_and(|w| w.ends_with('%'))
                || child
                    .attribute("class")
                    .is_some_and(|c| c.contains("uml-edge-label-bg"));
            if !is_bg {
                break;
            }
            continue;
        }
        if !child.has_tag_name("text") {
            continue;
        }
        let fs = child
            .attribute("font-size")
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or(11);
        if fs > 12 {
            continue;
        }
        let txt: String = child
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect::<String>()
            .trim()
            .to_string();
        if txt.is_empty() {
            continue;
        }
        let x: i32 = child
            .attribute("x")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let y: i32 = child
            .attribute("y")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let cw = 6;
        let w = (txt.chars().count() as i32) * cw;
        let (x1, x2) = match child.attribute("text-anchor").unwrap_or("start") {
            "middle" => (x - w / 2, x + (w + 1) / 2),
            "end" => (x - w, x),
            _ => (x, x + w),
        };
        let ascent = (fs * 85 + 50) / 100;
        let descent = (fs * 25 + 50) / 100;
        out.push(TextGeom {
            text: txt,
            x1,
            y1: y - ascent,
            x2,
            y2: y + descent,
        });
    }
    out
}

fn parse_package_tabs(doc: &Document<'_>) -> Vec<RectBox> {
    doc.root_element()
        .children()
        .filter(|n| {
            n.has_tag_name("rect")
                && n.attribute("stroke") == Some("#6366f1")
                && n.attribute("height") == Some("24")
        })
        .map(|n| RectBox {
            id: "tab".to_string(),
            x: n.attribute("x").unwrap().parse().unwrap(),
            y: n.attribute("y").unwrap().parse().unwrap(),
            w: n.attribute("width").unwrap().parse().unwrap(),
            h: n.attribute("height").unwrap().parse().unwrap(),
        })
        .collect()
}

fn seg_intersects_text(a: (i32, i32), b: (i32, i32), t: &TextGeom) -> bool {
    let (min_x, max_x) = (a.0.min(b.0), a.0.max(b.0));
    let (min_y, max_y) = (a.1.min(b.1), a.1.max(b.1));
    if max_x < t.x1 || min_x > t.x2 || max_y < t.y1 || min_y > t.y2 {
        return false;
    }
    a.0 == b.0 || a.1 == b.1
}

/// General geometric contract enforced across class diagrams:
/// 1. Zero horizontal collinear overlap (> 1 px) between distinct edges.
/// 2. Zero non-inheritance vertical collinear overlap (> 1 px) between distinct edges.
/// 3. Distinct converging `marker-end` arrowheads (>= 8 px apart) with non-squashed
///    final stubs (>= `min_end_stub_px`).
/// 4. Every edge label, multiplicity, role, and stereotype stays inside the
///    viewport, strictly outside every class box and package tab, unbisected by
///    any edge segment, and non-overlapping with every other relation text.
fn assert_clean_class_routing_and_labels(fixture_name: &str, svg: &str, min_end_stub_px: i32) {
    let doc =
        Document::parse(svg).unwrap_or_else(|err| panic!("{fixture_name}: invalid SVG: {err}"));
    let (vw, vh) = parse_svg_dimensions(&doc);
    let nodes = parse_class_nodes(&doc);
    assert_no_node_overlaps(&nodes);
    let tabs = parse_package_tabs(&doc);
    let rels = parse_visible_relations(&doc);
    let texts = parse_relation_texts(&doc);

    struct RelationSeg<'a> {
        edge_idx: usize,
        from: &'a str,
        to: &'a str,
        a: (i32, i32),
        b: (i32, i32),
        marker_start: &'a str,
    }

    let mut segs: Vec<RelationSeg<'_>> = Vec::new();
    for (idx, r) in rels.iter().enumerate() {
        for w in r.pts.windows(2) {
            if w[0] != w[1] {
                segs.push(RelationSeg {
                    edge_idx: idx,
                    from: r.from.as_str(),
                    to: r.to.as_str(),
                    a: w[0],
                    b: w[1],
                    marker_start: r.marker_start.as_str(),
                });
            }
        }
    }

    // 1 & 2: No collinear horizontal or non-inheritance vertical overlaps.
    for (i, s1) in segs.iter().enumerate() {
        for s2 in &segs[i + 1..] {
            if s1.edge_idx == s2.edge_idx {
                continue;
            }
            let (f1, t1, a1, b1, ms1) = (s1.from, s1.to, s1.a, s1.b, s1.marker_start);
            let (f2, t2, a2, b2, ms2) = (s2.from, s2.to, s2.a, s2.b, s2.marker_start);
            if a1.1 == b1.1 && a2.1 == b2.1 && (a1.1 - a2.1).abs() <= 1 {
                let overlap =
                    a1.0.max(b1.0).min(a2.0.max(b2.0)) - a1.0.min(b1.0).max(a2.0.min(b2.0));
                assert!(
                    overlap <= 1,
                    "{fixture_name}: collinear horizontal overlap ({overlap}px at y={}) between {f1}->{t1} and {f2}->{t2}",
                    a1.1
                );
            }
            if a1.0 == b1.0 && a2.0 == b2.0 && (a1.0 - a2.0).abs() <= 1 {
                let both_inherit = ms1.contains("arrow-triangle") && ms2.contains("arrow-triangle");
                if !both_inherit {
                    let overlap =
                        a1.1.max(b1.1).min(a2.1.max(b2.1)) - a1.1.min(b1.1).max(a2.1.min(b2.1));
                    assert!(
                        overlap <= 1,
                        "{fixture_name}: collinear vertical overlap ({overlap}px at x={}) between {f1}->{t1} and {f2}->{t2}",
                        a1.0
                    );
                }
            }
        }
    }

    // 3: Converging arrowheads separated and final stub non-squashed.
    let end_markers: Vec<(&str, &str, (i32, i32), i32)> = rels
        .iter()
        .filter(|r| !r.marker_end.is_empty())
        .map(|r| {
            let n = r.pts.len();
            let a = r.pts[n - 2];
            let b = r.pts[n - 1];
            let stub = (b.0 - a.0).abs() + (b.1 - a.1).abs();
            (r.from.as_str(), r.to.as_str(), b, stub)
        })
        .collect();
    for &(f, t, tip, stub) in &end_markers {
        assert!(
            stub >= min_end_stub_px,
            "{fixture_name}: target stub {stub}px < {min_end_stub_px}px on {f}->{t} at {tip:?}"
        );
    }
    for (i, &(f1, t1, p1, _)) in end_markers.iter().enumerate() {
        for &(f2, t2, p2, _) in &end_markers[i + 1..] {
            let dist = (((p1.0 - p2.0) as f64).hypot((p1.1 - p2.1) as f64)).round() as i32;
            assert!(
                dist >= 8,
                "{fixture_name}: colliding target arrowheads ({dist}px at {p1:?}) on {f1}->{t1} vs {f2}->{t2}"
            );
        }
    }

    // 4: Relation labels and multiplicities clear of nodes, tabs, edges, and each other.
    for (i, t) in texts.iter().enumerate() {
        assert!(
            t.x1 >= 0 && t.x2 <= vw && t.y1 >= 0 && t.y2 <= vh,
            "{fixture_name}: relation text `{}` ({t:?}) clipped outside {vw}x{vh}",
            t.text
        );
        for nb in &nodes {
            assert!(
                !t.overlaps_rect(nb),
                "{fixture_name}: relation text `{}` ({t:?}) overlaps node `{}` ({nb:?})",
                t.text,
                nb.id
            );
        }
        for tb in &tabs {
            assert!(
                !t.overlaps_rect(tb),
                "{fixture_name}: relation text `{}` ({t:?}) overlaps package tab ({tb:?})",
                t.text
            );
        }
        for s in &segs {
            assert!(
                !seg_intersects_text(s.a, s.b, t),
                "{fixture_name}: relation text `{}` ({t:?}) bisected by {}->{} segment {:?}->{:?}",
                t.text,
                s.from,
                s.to,
                s.a,
                s.b
            );
        }
        for other in &texts[i + 1..] {
            assert!(
                !t.overlaps_text(other),
                "{fixture_name}: relation text `{}` ({t:?}) overlaps `{}` ({other:?})",
                t.text,
                other.text
            );
        }
    }
}

#[test]
fn class_32_association_class_deep_packages_routing_multiplicities_and_labels() {
    let src = include_str!("../docs/examples/class/32_association_class_deep_packages.puml");
    let svg = render_svg(src);
    assert_clean_class_routing_and_labels("32_association_class_deep_packages", &svg, 12);

    let doc = Document::parse(&svg).expect("valid SVG");
    let texts = parse_relation_texts(&doc);
    let count_text = |needle: &str| texts.iter().filter(|t| t.text == needle).count();
    assert_eq!(
        count_text("1..*"),
        2,
        "expected both 1..* multiplicities visible"
    );
    assert_eq!(
        count_text("0..*"),
        2,
        "expected both 0..* multiplicities visible"
    );
    assert_eq!(count_text("1"), 2, "expected both 1 multiplicities visible");
    assert_eq!(count_text("has"), 1, "expected 'has' edge label");
    assert_eq!(
        count_text("publishes"),
        1,
        "expected 'publishes' edge label"
    );

    // Verify Department->Report ('publishes') and ReportBinding->Report land on
    // distinct x-ports at Report's top boundary.
    let rels = parse_visible_relations(&doc);
    let dept_report = rels
        .iter()
        .find(|r| r.from.ends_with("Department") && r.to.ends_with("Report"))
        .expect("Department->Report relation");
    let binding_report = rels
        .iter()
        .find(|r| r.from.ends_with("ReportBinding") && r.to.ends_with("Report"))
        .expect("ReportBinding->Report relation");
    let dr_tip = *dept_report.pts.last().unwrap();
    let br_tip = *binding_report.pts.last().unwrap();
    assert!(
        (dr_tip.0 - br_tip.0).abs() >= 10,
        "Department->Report ({dr_tip:?}) and ReportBinding->Report ({br_tip:?}) must enter Report at distinct ports"
    );

    // PaySlip *-- Deduction horizontal jog must clear the 14px filled diamond.
    let payslip_ded = rels
        .iter()
        .find(|r| r.from.ends_with("PaySlip") && r.to.ends_with("Deduction"))
        .expect("PaySlip->Deduction relation");
    if payslip_ded.pts.len() >= 4 {
        assert!(
            payslip_ded.pts[1].1 >= payslip_ded.pts[0].1 + 14,
            "PaySlip*--Deduction bend y={} should clear the 14px diamond starting at y={}",
            payslip_ded.pts[1].1,
            payslip_ded.pts[0].1
        );
    }
}

#[test]
fn class_14_nested_packages_non_collinear_corridor_and_distinct_arrowheads() {
    let src = include_str!("../docs/examples/class/14_nested_packages.puml");
    let svg = render_svg(src);
    assert_clean_class_routing_and_labels("14_nested_packages", &svg, 12);

    let doc = Document::parse(&svg).expect("valid SVG");
    let find_frame = |group: &str| -> RectBox {
        let el = doc
            .descendants()
            .find(|n| {
                n.has_tag_name("rect")
                    && n.attribute("class")
                        .is_some_and(|c| c.contains("uml-group-frame"))
                    && n.attribute("data-uml-group") == Some(group)
            })
            .unwrap_or_else(|| panic!("missing group frame `{group}`"));
        RectBox {
            id: group.to_string(),
            x: el.attribute("x").unwrap().parse().unwrap(),
            y: el.attribute("y").unwrap().parse().unwrap(),
            w: el.attribute("width").unwrap().parse().unwrap(),
            h: el.attribute("height").unwrap().parse().unwrap(),
        }
    };
    let upper_bot = find_frame("repository")
        .bottom()
        .max(find_frame("service").bottom());
    let domain_top = find_frame("domain").y;
    let rels = parse_visible_relations(&doc);
    assert_eq!(rels.len(), 4);
    for r in &rels {
        let horiz: Vec<i32> = r
            .pts
            .windows(2)
            .filter(|w| w[0].1 == w[1].1 && w[0].0 != w[1].0)
            .map(|w| w[0].1)
            .collect();
        assert!(
            !horiz.is_empty(),
            "expected horizontal routing segment on {}->{}",
            r.from,
            r.to
        );
        for y in horiz {
            assert!(
                y > upper_bot && y < domain_top,
                "cross-package track y={y} on {}->{} must sit in clear corridor ({upper_bot}..{domain_top})",
                r.from,
                r.to
            );
        }
    }
}

#[test]
fn class_corpus_routing_multiplicity_and_label_contracts() {
    let fixtures: &[(&str, &str)] = &[
        (
            "01_basic",
            include_str!("../docs/examples/class/01_basic.puml"),
        ),
        (
            "03_composition_aggregation",
            include_str!("../docs/examples/class/03_composition_aggregation.puml"),
        ),
        (
            "04_dependency",
            include_str!("../docs/examples/class/04_dependency.puml"),
        ),
        (
            "06_abstract_interface",
            include_str!("../docs/examples/class/06_abstract_interface.puml"),
        ),
        (
            "08_packages",
            include_str!("../docs/examples/class/08_packages.puml"),
        ),
        (
            "10_full_domain",
            include_str!("../docs/examples/class/10_full_domain.puml"),
        ),
        (
            "12_all_relations",
            include_str!("../docs/examples/class/12_all_relations.puml"),
        ),
        (
            "13_abstract_interface",
            include_str!("../docs/examples/class/13_abstract_interface.puml"),
        ),
        (
            "15_enum_annotation",
            include_str!("../docs/examples/class/15_enum_annotation.puml"),
        ),
        (
            "31_generic_types_container",
            include_str!("../docs/examples/class/31_generic_types_container.puml"),
        ),
    ];
    for &(name, src) in fixtures {
        let svg = render_svg(src);
        assert_clean_class_routing_and_labels(name, &svg, 12);
    }
}

#[test]
fn synthetic_multi_input_multiplicities_roles_and_packages_stay_clear() {
    let src = r#"@startuml
title Synthetic Routing, Multiplicity, and Label Contract
package api {
  class Gateway {
    +route(path: String): Response
  }
  class AuthFilter {
    +verify(token: String): bool
  }
}
package core {
  class Ledger {
    +id: UUID
    +balance: Decimal
  }
  class AuditEntry {
    +timestamp: Instant
    +detail: String
  }
}
package storage {
  class Repository {
    +save(item: Object): void
  }
}
Gateway "1" --> "1..*" Ledger : submits
AuthFilter "1" --> "0..*" Ledger : validates
Gateway --> Repository : checkpoints
Ledger "1" *-- "0..*" AuditEntry : records
Ledger "0..*" --> "1" Repository : persists
@enduml
"#;
    let svg = render_svg(src);
    assert_clean_class_routing_and_labels("synthetic_multi_input", &svg, 12);

    let doc = Document::parse(&svg).expect("valid SVG");
    let texts = parse_relation_texts(&doc);
    for expected in [
        "1",
        "1..*",
        "0..*",
        "submits",
        "validates",
        "checkpoints",
        "records",
        "persists",
    ] {
        assert!(
            texts.iter().any(|t| t.text == expected),
            "expected visible relation text `{expected}`, got {:?}",
            texts.iter().map(|t| &t.text).collect::<Vec<_>>()
        );
    }
}
