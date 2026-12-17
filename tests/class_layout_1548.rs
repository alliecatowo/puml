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
        w < 1250 && aspect <= 3.6,
        "14_nested_packages should cluster packages cleanly (< 1250px wide), got {w}x{h} (aspect={aspect:.2})"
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
    let mut in_relations = false;
    for child in doc.root_element().children().filter(|n| n.is_element()) {
        let cls = child.attribute("class").unwrap_or_default();
        if cls.contains("uml-relation") {
            in_relations = true;
            continue;
        }
        if !in_relations {
            continue;
        }
        if cls.contains("uml-node") {
            break;
        }
        if child.has_tag_name("rect") {
            let is_bg = child.attribute("width").is_some_and(|w| w.ends_with('%'))
                || cls.contains("uml-edge-label-bg");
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

fn marker_len_and_half_w(marker_attr: &str) -> Option<(i32, i32)> {
    if marker_attr.contains("#arrow-triangle-filled)") {
        Some((11, 6))
    } else if marker_attr.contains("#arrow-triangle)") {
        Some((15, 7))
    } else if marker_attr.contains("#arrow-diamond-filled)")
        || marker_attr.contains("#arrow-diamond-open)")
    {
        Some((14, 5))
    } else if marker_attr.contains("#arrow-open)") {
        Some((9, 5))
    } else {
        None
    }
}

fn marker_bbox(
    tip: (i32, i32),
    toward: (i32, i32),
    len: i32,
    half_w: i32,
) -> Option<(i32, i32, i32, i32)> {
    let dx = toward.0 - tip.0;
    let dy = toward.1 - tip.1;
    if dx == 0 && dy > 0 {
        Some((tip.0 - half_w, tip.1, tip.0 + half_w, tip.1 + len))
    } else if dx == 0 && dy < 0 {
        Some((tip.0 - half_w, tip.1 - len, tip.0 + half_w, tip.1))
    } else if dy == 0 && dx > 0 {
        Some((tip.0, tip.1 - half_w, tip.0 + len, tip.1 + half_w))
    } else if dy == 0 && dx < 0 {
        Some((tip.0 - len, tip.1 - half_w, tip.0, tip.1 + half_w))
    } else {
        None
    }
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
        is_first_seg: bool,
    }

    let mut segs: Vec<RelationSeg<'_>> = Vec::new();
    for (idx, r) in rels.iter().enumerate() {
        let mut first = true;
        for w in r.pts.windows(2) {
            if w[0] != w[1] {
                segs.push(RelationSeg {
                    edge_idx: idx,
                    from: r.from.as_str(),
                    to: r.to.as_str(),
                    a: w[0],
                    b: w[1],
                    marker_start: r.marker_start.as_str(),
                    is_first_seg: first,
                });
                first = false;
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

    // 3b: Every terminal marker stub must be >= its SVG marker length, and
    //     no edge segment may slice through another edge's start/end marker bbox.
    struct MarkerBox<'a> {
        edge_idx: usize,
        from: &'a str,
        to: &'a str,
        side: &'static str,
        attr: &'a str,
        tip: (i32, i32),
        bbox: (i32, i32, i32, i32),
    }
    let mut marker_boxes: Vec<MarkerBox<'_>> = Vec::new();
    for (idx, r) in rels.iter().enumerate() {
        if let Some((req_len, hw)) = marker_len_and_half_w(&r.marker_start) {
            if let Some(first_seg) = r.pts.windows(2).find(|w| w[0] != w[1]) {
                let stub = (first_seg[1].0 - first_seg[0].0).abs()
                    + (first_seg[1].1 - first_seg[0].1).abs();
                assert!(
                    stub >= req_len,
                    "{fixture_name}: start stub {stub}px < {req_len}px for {} on {}->{} (pts={:?})",
                    r.marker_start,
                    r.from,
                    r.to,
                    r.pts
                );
                if let Some(bbox) = marker_bbox(first_seg[0], first_seg[1], req_len, hw) {
                    marker_boxes.push(MarkerBox {
                        edge_idx: idx,
                        from: r.from.as_str(),
                        to: r.to.as_str(),
                        side: "start",
                        attr: r.marker_start.as_str(),
                        tip: first_seg[0],
                        bbox,
                    });
                }
            }
        }
        if let Some((req_len, hw)) = marker_len_and_half_w(&r.marker_end) {
            if let Some(last_seg) = r.pts.windows(2).rev().find(|w| w[0] != w[1]) {
                let stub =
                    (last_seg[1].0 - last_seg[0].0).abs() + (last_seg[1].1 - last_seg[0].1).abs();
                assert!(
                    stub >= req_len,
                    "{fixture_name}: end stub {stub}px < {req_len}px for {} on {}->{} (pts={:?})",
                    r.marker_end,
                    r.from,
                    r.to,
                    r.pts
                );
                if let Some(bbox) = marker_bbox(last_seg[1], last_seg[0], req_len, hw) {
                    marker_boxes.push(MarkerBox {
                        edge_idx: idx,
                        from: r.from.as_str(),
                        to: r.to.as_str(),
                        side: "end",
                        attr: r.marker_end.as_str(),
                        tip: last_seg[1],
                        bbox,
                    });
                }
            }
        }
    }
    for s in &segs {
        let s_min_x = s.a.0.min(s.b.0);
        let s_max_x = s.a.0.max(s.b.0);
        let s_min_y = s.a.1.min(s.b.1);
        let s_max_y = s.a.1.max(s.b.1);
        for m in &marker_boxes {
            if m.edge_idx == s.edge_idx {
                continue;
            }
            // Shared UML inheritance stem leaving the exact same superclass triangle port.
            if m.side == "start"
                && m.attr.contains("#arrow-triangle)")
                && s.is_first_seg
                && s.a == m.tip
                && s.from == m.from
                && s.marker_start == m.attr
            {
                continue;
            }
            let (mx1, my1, mx2, my2) = m.bbox;
            let hits = s_max_x > mx1 && s_min_x < mx2 && s_max_y > my1 && s_min_y < my2;
            assert!(
                !hits,
                "{fixture_name}: edge {}->{} segment {:?}->{:?} intersects {} marker {} ({:?}) of {}->{}",
                s.from,
                s.to,
                s.a,
                s.b,
                m.side,
                m.attr,
                m.bbox,
                m.from,
                m.to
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

    // 5: Visible edge segments must clear every opaque package header tab
    //    (padded horizontally by 6 px), and package frames must paint before
    //    relations which paint before nodes.
    for s in &segs {
        let min_x = s.a.0.min(s.b.0);
        let max_x = s.a.0.max(s.b.0);
        let min_y = s.a.1.min(s.b.1);
        let max_y = s.a.1.max(s.b.1);
        for tb in &tabs {
            let hits_tab =
                max_x >= tb.x - 6 && min_x <= tb.right() + 6 && max_y > tb.y && min_y < tb.bottom();
            assert!(
                !hits_tab,
                "{fixture_name}: edge {}->{} segment {:?}->{:?} intersects padded package tab ({tb:?})",
                s.from,
                s.to,
                s.a,
                s.b
            );
        }
    }
    let mut last_frame_pos: Option<usize> = None;
    let mut first_rel_pos: Option<usize> = None;
    let mut last_rel_pos: Option<usize> = None;
    let mut first_node_pos: Option<usize> = None;
    for (idx, child) in doc
        .root_element()
        .children()
        .filter(|n| n.is_element())
        .enumerate()
    {
        let cls = child.attribute("class").unwrap_or_default();
        if cls.contains("uml-group-frame") {
            last_frame_pos = Some(idx);
        } else if cls.contains("uml-relation") {
            first_rel_pos.get_or_insert(idx);
            last_rel_pos = Some(idx);
        } else if cls.contains("uml-node") {
            first_node_pos.get_or_insert(idx);
        }
    }
    if let (Some(lf), Some(fr)) = (last_frame_pos, first_rel_pos) {
        assert!(
            lf < fr,
            "{fixture_name}: package frames (last idx={lf}) must paint BEFORE relations (first idx={fr})"
        );
    }
    if let (Some(lr), Some(fn_)) = (last_rel_pos, first_node_pos) {
        assert!(
            lr < fn_,
            "{fixture_name}: relations (last idx={lr}) must paint BEFORE class nodes (first idx={fn_})"
        );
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

    // PaySlip *-- Deduction diamond must attach flush to PaySlip.bottom and
    // its horizontal jog must clear the 14px filled diamond.
    let nodes = parse_class_nodes(&doc);
    let payslip = nodes
        .iter()
        .find(|n| n.id.ends_with("PaySlip"))
        .expect("PaySlip node");
    let payslip_ded = rels
        .iter()
        .find(|r| r.from.ends_with("PaySlip") && r.to.ends_with("Deduction"))
        .expect("PaySlip->Deduction relation");
    assert!(
        (payslip_ded.pts[0].1 - payslip.bottom()).abs() <= 2,
        "PaySlip*--Deduction start y={} must sit flush on PaySlip.bottom={}",
        payslip_ded.pts[0].1,
        payslip.bottom()
    );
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

fn assert_flush_diamonds(fixture_name: &str, svg: &str) {
    let doc = Document::parse(svg).expect("valid SVG");
    let nodes = parse_class_nodes(&doc);
    let rels = parse_visible_relations(&doc);
    let find_node = |name: &str| {
        nodes
            .iter()
            .find(|n| n.id == name || n.id.rsplit("::").next() == Some(name))
    };
    let mut checked = 0usize;
    for r in &rels {
        if r.marker_start.contains("arrow-diamond") {
            if let Some(nb) = find_node(&r.from) {
                let p = r.pts[0];
                let dist = (p.0 - nb.x)
                    .abs()
                    .min((p.0 - nb.right()).abs())
                    .min((p.1 - nb.y).abs())
                    .min((p.1 - nb.bottom()).abs());
                assert!(
                    dist <= 2,
                    "{fixture_name}: diamond start {:?} on {}->{} is {dist}px from box {nb:?} (expected <= 2px)",
                    p,
                    r.from,
                    r.to
                );
                checked += 1;
            }
        }
        if r.marker_end.contains("arrow-diamond") {
            if let Some(nb) = find_node(&r.to) {
                let p = *r.pts.last().unwrap();
                let dist = (p.0 - nb.x)
                    .abs()
                    .min((p.0 - nb.right()).abs())
                    .min((p.1 - nb.y).abs())
                    .min((p.1 - nb.bottom()).abs());
                assert!(
                    dist <= 2,
                    "{fixture_name}: diamond end {:?} on {}->{} is {dist}px from box {nb:?} (expected <= 2px)",
                    p,
                    r.from,
                    r.to
                );
                checked += 1;
            }
        }
    }
    assert!(
        checked > 0,
        "{fixture_name}: expected at least one diamond relation"
    );
}

#[test]
fn class_flush_diamonds_and_crossing_free_address_ports() {
    for (name, src) in [
        (
            "03_composition_aggregation",
            include_str!("../docs/examples/class/03_composition_aggregation.puml"),
        ),
        (
            "10_full_domain",
            include_str!("../docs/examples/class/10_full_domain.puml"),
        ),
        (
            "12_all_relations",
            include_str!("../docs/examples/class/12_all_relations.puml"),
        ),
    ] {
        let svg = render_svg(src);
        assert_clean_class_routing_and_labels(name, &svg, 12);
        assert_flush_diamonds(name, &svg);
    }

    // In 10_full_domain, User-->Address (rank 1->3) must take the outer right
    // port on Address so Order-->Address (rank 2->3) nests cleanly inside with
    // zero crossing.
    let domain_svg = render_svg(include_str!("../docs/examples/class/10_full_domain.puml"));
    let doc = Document::parse(&domain_svg).expect("valid SVG");
    let rels = parse_visible_relations(&doc);
    let user_addr = rels
        .iter()
        .find(|r| r.from == "User" && r.to == "Address")
        .expect("User->Address");
    let order_addr = rels
        .iter()
        .find(|r| r.from == "Order" && r.to == "Address")
        .expect("Order->Address");
    let u_tip_x = user_addr.pts.last().unwrap().0;
    let o_tip_x = order_addr.pts.last().unwrap().0;
    assert!(
        u_tip_x > o_tip_x,
        "User->Address tip x={u_tip_x} must sit right (outer) of Order->Address tip x={o_tip_x} to eliminate crossing"
    );
}

#[test]
fn class_07_stereotypes_smart_shape_header_separation_pill_clip_and_cylinder_interior() {
    let src = include_str!("../docs/examples/class/07_stereotypes.puml");
    let svg = render_svg(src);
    assert_clean_class_routing_and_labels("07_stereotypes", &svg, 12);

    let doc = Document::parse(&svg).expect("valid SVG");
    let texts: Vec<(String, i32)> = doc
        .descendants()
        .filter(|n| n.has_tag_name("text"))
        .filter_map(|n| {
            let txt = n.text()?.trim().to_string();
            let y: i32 = n.attribute("y")?.parse().ok()?;
            Some((txt, y))
        })
        .collect();
    let find_y = |needle: &str| -> i32 {
        texts
            .iter()
            .find(|(t, _)| t == needle)
            .unwrap_or_else(|| panic!("missing text `{needle}` in {texts:?}"))
            .1
    };

    for (stereo, name) in [
        ("\u{ab}controller\u{bb}", "UserController"),
        ("\u{ab}service\u{bb}", "UserService"),
        ("\u{ab}repository\u{bb}", "UserRepository"),
    ] {
        let sy = find_y(stereo);
        let ny = find_y(name);
        assert!(
            ny - sy >= 14,
            "smart-shape `{name}` baseline gap ({ny} - {sy} = {}) must be >= 14px",
            ny - sy
        );
    }

    // Pill header must be an exact clipped <path> (not an overhanging <rect>),
    // and its separator line must stay inside the pill x bounds.
    let pill = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("rect")
                && n.attribute("class")
                    .is_some_and(|c| c.contains("uml-stereotype-service"))
        })
        .expect("pill rect");
    let px: f64 = pill.attribute("x").unwrap().parse().unwrap();
    let pw: f64 = pill.attribute("width").unwrap().parse().unwrap();
    let py: f64 = pill.attribute("y").unwrap().parse().unwrap();
    let ph: f64 = pill.attribute("height").unwrap().parse().unwrap();
    let pill_header = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("path") && n.attribute("class") == Some("uml-stereotype-service-header")
        })
        .expect("pill header must be an arc-clipped <path>");
    assert!(
        pill_header
            .attribute("d")
            .unwrap_or_default()
            .contains(" A "),
        "pill header path must trace circular arcs matching the pill border"
    );
    let sep_line = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("line")
                && n.attribute("y1")
                    .and_then(|v| v.parse::<f64>().ok())
                    .is_some_and(|y| y > py && y < py + ph)
                && n.attribute("y1") == n.attribute("y2")
        })
        .expect("pill horizontal separator line");
    let lx1: f64 = sep_line.attribute("x1").unwrap().parse().unwrap();
    let lx2: f64 = sep_line.attribute("x2").unwrap().parse().unwrap();
    assert!(
        lx1 >= px - 0.5 && lx2 <= px + pw + 0.5,
        "pill separator [{lx1}..{lx2}] must stay inside pill bounds [{px}..{}]",
        px + pw
    );

    // Cylinder stereotype & class name must both sit cleanly inside the body
    // below the top ellipse rim and above the bottom ellipse rim.
    let top_ell = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("ellipse")
                && n.attribute("class") == Some("uml-stereotype-repository-header")
        })
        .expect("cylinder top ellipse");
    let cy_top: i32 = top_ell.attribute("cy").unwrap().parse().unwrap();
    let ell_ry: i32 = top_ell.attribute("ry").unwrap().parse().unwrap();
    let bot_ell = doc
        .descendants()
        .find(|n| {
            n.has_tag_name("ellipse")
                && n.attribute("class") != Some("uml-stereotype-repository-header")
        })
        .expect("cylinder bottom ellipse");
    let cy_bot: i32 = bot_ell.attribute("cy").unwrap().parse().unwrap();
    let repo_stereo_y = find_y("\u{ab}repository\u{bb}");
    let repo_name_y = find_y("UserRepository");
    assert!(
        repo_stereo_y - 9 >= cy_top + ell_ry,
        "cylinder stereotype top ({}) must sit below top ellipse rim ({})",
        repo_stereo_y - 9,
        cy_top + ell_ry
    );
    assert!(
        repo_name_y + 3 <= cy_bot - ell_ry,
        "cylinder name bottom ({}) must sit above bottom ellipse rim ({})",
        repo_name_y + 3,
        cy_bot - ell_ry
    );
}

#[test]
fn class_16_interface_hierarchy_has_no_edge_label_bg_inside_nodes() {
    let src = include_str!("../docs/examples/class/16_interface_hierarchy.puml");
    let svg = render_svg(src);
    let doc = Document::parse(&svg).expect("valid SVG");
    let nodes = parse_class_nodes(&doc);
    let bg_rects: Vec<RectBox> = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("rect")
                && n.attribute("class")
                    .is_some_and(|c| c.contains("uml-edge-label-bg"))
        })
        .map(|n| RectBox {
            id: "bg".to_string(),
            x: n.attribute("x").unwrap().parse().unwrap(),
            y: n.attribute("y").unwrap().parse().unwrap(),
            w: n.attribute("width").unwrap().parse().unwrap(),
            h: n.attribute("height").unwrap().parse().unwrap(),
        })
        .collect();
    for bg in &bg_rects {
        for node in &nodes {
            assert!(
                !bg.overlaps(node),
                "unexpected uml-edge-label-bg ({bg:?}) painted inside class node `{}` ({node:?})",
                node.id
            );
        }
    }
    assert!(
        bg_rects.is_empty(),
        "16_interface_hierarchy has no edge labels and must emit zero uml-edge-label-bg rects"
    );
}

fn split_uml_blocks(src: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut in_block = false;
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("@startuml") {
            in_block = true;
            current.clear();
        }
        if in_block {
            current.push_str(line);
            current.push('\n');
        }
        if trimmed.starts_with("@enduml") && in_block {
            blocks.push(std::mem::take(&mut current));
            in_block = false;
        }
    }
    blocks
}

#[test]
fn class_17_design_patterns_detour_lanes_and_flush_diamonds() {
    let src = include_str!("../docs/examples/class/17_design_patterns.puml");
    let blocks = split_uml_blocks(src);
    assert_eq!(blocks.len(), 9, "expected 9 design pattern diagrams");
    let pages: Vec<String> = blocks.iter().map(|b| render_svg(b)).collect();

    for (idx, page_svg) in pages.iter().enumerate() {
        let name = format!("17_design_patterns-{}", idx + 1);
        // Single-track 30px-gap patterns with start triangles reserve 19px top
        // and 11px bottom (>= 9px arrow-open); multi-track & labeled patterns
        // reserve >= 16px target stubs.
        let min_stub = if matches!(idx, 0 | 3 | 5 | 8) { 14 } else { 11 };
        assert_clean_class_routing_and_labels(&name, page_svg, min_stub);
        // Zero uml-edge-label-bg overlays inside class boxes across all 9 pages.
        let doc = Document::parse(page_svg).expect("valid SVG");
        let nodes = parse_class_nodes(&doc);
        for n in doc.descendants() {
            if n.has_tag_name("rect")
                && n.attribute("class")
                    .is_some_and(|c| c.contains("uml-edge-label-bg"))
            {
                let bg = RectBox {
                    id: "bg".to_string(),
                    x: n.attribute("x").unwrap().parse().unwrap(),
                    y: n.attribute("y").unwrap().parse().unwrap(),
                    w: n.attribute("width").unwrap().parse().unwrap(),
                    h: n.attribute("height").unwrap().parse().unwrap(),
                };
                for node in &nodes {
                    assert!(
                        !bg.overlaps(node),
                        "{name}: uml-edge-label-bg ({bg:?}) overlaps class node `{}` ({node:?})",
                        node.id
                    );
                }
            }
        }
    }

    // Page 6 (Chain of Responsibility): Handler->RateLimitHandler and
    // Handler->BusinessHandler must use distinct vertical detour x-lanes.
    let page6_doc = Document::parse(&pages[5]).expect("valid SVG");
    let rels6 = parse_visible_relations(&page6_doc);
    let h_rl = rels6
        .iter()
        .find(|r| r.from == "Handler" && r.to == "RateLimitHandler")
        .expect("Handler->RateLimitHandler");
    let h_bh = rels6
        .iter()
        .find(|r| r.from == "Handler" && r.to == "BusinessHandler")
        .expect("Handler->BusinessHandler");
    let detour_x_rl = h_rl.pts.iter().map(|p| p.0).max().unwrap();
    let detour_x_bh = h_bh.pts.iter().map(|p| p.0).max().unwrap();
    assert!(
        (detour_x_rl - detour_x_bh).abs() >= 10,
        "17_design_patterns-6 multi-rank detours must use distinct x-lanes (got {detour_x_rl} vs {detour_x_bh})"
    );

    // Pages 5, 7, 8, 9 carry aggregation/composition diamonds — all must be flush.
    for page_num in [5usize, 7, 8, 9] {
        assert_flush_diamonds(
            &format!("17_design_patterns-{page_num}"),
            &pages[page_num - 1],
        );
    }

    // Also enforce full routing, terminal stub, and marker-clearance contracts
    // across all 4 pages of 21_architecture_patterns.puml.
    let arch_src = include_str!("../docs/examples/class/21_architecture_patterns.puml");
    let arch_blocks = split_uml_blocks(arch_src);
    assert_eq!(
        arch_blocks.len(),
        4,
        "expected 4 architecture pattern diagrams"
    );
    for (idx, block) in arch_blocks.iter().enumerate() {
        let name = format!("21_architecture_patterns-{}", idx + 1);
        let svg = render_svg(block);
        let min_stub = if idx == 2 { 11 } else { 12 };
        assert_clean_class_routing_and_labels(&name, &svg, min_stub);
        if idx == 1 {
            assert_flush_diamonds(&name, &svg);
        }
    }
}

#[test]
fn synthetic_narrow_node_wide_package_tab_exercises_case_b_interior_corridor_detour() {
    let single_src = r#"@startuml
package "api" {
  class "Client" as C
}
package "very_long_package_name_wider_than_node" {
  class "A" as A
}
C --> A
@enduml
"#;
    let single_svg = render_svg(single_src);
    assert_clean_class_routing_and_labels("synthetic_wide_tab_single", &single_svg, 12);
    let doc = Document::parse(&single_svg).expect("valid SVG");
    assert_all_polylines_orthogonal(&doc);
    let rels = parse_visible_relations(&doc);
    assert_eq!(rels.len(), 1);
    assert!(
        rels[0].pts.len() >= 6,
        "wide-tab Case B interior-corridor detour should emit >= 6 orthogonal waypoints, got {:?}",
        rels[0].pts
    );

    let fanin_src = r#"@startuml
package "callers" {
  class "One" as C1
  class "Two" as C2
}
package "very_long_package_name_wider_than_node" {
  class "A" as A
}
C1 --> A
C2 --> A
@enduml
"#;
    let fanin_svg = render_svg(fanin_src);
    assert_clean_class_routing_and_labels("synthetic_wide_tab_fanin", &fanin_svg, 12);

    let nested_src = r#"@startuml
package "upstream" {
  class Producer
}
package "outer_wide_namespace_name" {
  package "inner_wide_subpackage_name" {
    class Consumer
  }
}
Producer --> Consumer
@enduml
"#;
    let nested_svg = render_svg(nested_src);
    assert_clean_class_routing_and_labels("synthetic_nested_wide_tabs", &nested_svg, 12);
}
