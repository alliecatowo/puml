//! C4 relations must not run through node bodies (#1497).

use puml::render_source_to_svg;

/// `(x, y, width, height)` of every C4 node body (the `rx="8"` rectangles).
fn node_boxes(svg: &str) -> Vec<(f64, f64, f64, f64)> {
    svg.split('<')
        .filter(|tag| tag.starts_with("rect ") && tag.contains(" rx=\"8\""))
        .map(|tag| {
            let num = |name: &str| attr(tag, name).parse::<f64>().expect("numeric rect attr");
            (num("x"), num("y"), num("width"), num("height"))
        })
        .collect()
}

fn attr<'a>(tag: &'a str, name: &str) -> &'a str {
    let key = format!(" {name}=\"");
    let start = tag.find(&key).expect("attribute") + key.len();
    let len = tag[start..].find('"').expect("closing quote");
    &tag[start..start + len]
}

/// True when an axis-aligned or diagonal segment enters the box interior.
fn enters(a: (f64, f64), b: (f64, f64), (x, y, w, h): (f64, f64, f64, f64)) -> bool {
    (1..200).any(|step| {
        let t = f64::from(step) / 200.0;
        let px = a.0 + (b.0 - a.0) * t;
        let py = a.1 + (b.1 - a.1) * t;
        px > x + 1.0 && px < x + w - 1.0 && py > y + 1.0 && py < y + h - 1.0
    })
}

#[test]
fn c4_examples_route_relations_outside_node_bodies() {
    for source in [
        include_str!("../docs/examples/c4/02_person_system.puml"),
        include_str!("../docs/examples/c4/05_persons_only.puml"),
        include_str!("../docs/examples/c4/06_external_systems.puml"),
        include_str!("../docs/examples/c4/07_microservices.puml"),
        include_str!("../docs/examples/c4/11_system_landscape.puml"),
        include_str!("../docs/examples/c4/12_container_with_databases.puml"),
    ] {
        let svg = render_source_to_svg(source).expect("render C4 example");
        let boxes = node_boxes(&svg);
        assert!(!boxes.is_empty(), "expected node boxes");
        let edges: Vec<&str> = svg
            .split('<')
            .filter(|tag| tag.starts_with("polyline class=\"uml-relation\""))
            .collect();
        assert!(!edges.is_empty(), "expected routed relations");
        for edge in edges {
            let points: Vec<(f64, f64)> = attr(edge, "points")
                .split_whitespace()
                .map(|pair| {
                    let (x, y) = pair.split_once(',').expect("x,y");
                    (x.parse().expect("x"), y.parse().expect("y"))
                })
                .collect();
            for segment in points.windows(2) {
                assert!(
                    !boxes.iter().any(|&b| enters(segment[0], segment[1], b)),
                    "{} -> {} runs through a node: {segment:?}",
                    attr(edge, "data-uml-from"),
                    attr(edge, "data-uml-to"),
                );
            }
        }
    }
}
