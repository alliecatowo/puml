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
