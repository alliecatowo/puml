//! Geometric regression tests for nested deployment cluster containment (#1526).
//!
//! Verifies sibling-scope disjointness, foreign-node exclusion, 3D cube bevel
//! containment, dark-header edge avoidance, detour lane separation, edge-label
//! border clearance & attachment, sub-frame header clearance, and viewBox growth.

use std::collections::BTreeMap;

use puml::render_core::Rect;

const CUBE_BEVEL_OFFSET: i32 = 12;
const DARK_HEADER_H: i32 = 40;

#[derive(Debug, Clone, Copy)]
struct IRect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl IRect {
    fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    fn right(self) -> i32 {
        self.x + self.w
    }
    fn bottom(self) -> i32 {
        self.y + self.h
    }
    fn overlaps(self, o: Self) -> bool {
        self.right() > o.x && o.right() > self.x && self.bottom() > o.y && o.bottom() > self.y
    }
    fn contains(self, inner: Self) -> bool {
        self.x <= inner.x
            && self.y <= inner.y
            && inner.right() <= self.right()
            && inner.bottom() <= self.bottom()
    }
    fn with_3d_bevel(self) -> Self {
        Self::new(
            self.x,
            self.y - CUBE_BEVEL_OFFSET,
            self.w + CUBE_BEVEL_OFFSET,
            self.h + CUBE_BEVEL_OFFSET,
        )
    }
}

type RelationPolyline = (String, String, Vec<(i32, i32)>);

fn render_first(src: &str) -> puml::RenderArtifact {
    let mut arts = puml::render_source_to_artifacts(src).expect("deployment source should render");
    assert_eq!(arts.len(), 1);
    arts.pop().expect("artifact")
}

fn attr_str<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let s = tag.find(&format!("{attr}=\""))? + attr.len() + 2;
    Some(&tag[s..s + tag[s..].find('"')?])
}

fn attr_i32(tag: &str, attr: &str) -> i32 {
    attr_str(tag, attr).expect("attr").parse().expect("i32")
}

fn rect_attrs(tag: &str) -> IRect {
    IRect::new(
        attr_i32(tag, "x"),
        attr_i32(tag, "y"),
        attr_i32(tag, "width"),
        attr_i32(tag, "height"),
    )
}

fn for_each_tag<'a>(svg: &'a str, marker: &str, mut f: impl FnMut(&'a str, usize)) {
    let mut cur = 0;
    while let Some(rel) = svg[cur..].find(marker) {
        let idx = cur + rel;
        let s = svg[..=idx].rfind('<').expect("tag start");
        let e = idx + svg[idx..].find('>').expect("tag end");
        f(&svg[s..=e], e);
        cur = e + 1;
    }
}

fn parse_viewbox(svg: &str) -> IRect {
    let tag = &svg[..=svg.find('>').expect("<svg> close")];
    let n: Vec<i32> = attr_str(tag, "viewBox")
        .expect("viewBox")
        .split_whitespace()
        .map(|s| s.parse().expect("vb int"))
        .collect();
    IRect::new(n[0], n[1], n[2], n[3])
}

fn parse_groups(svg: &str) -> BTreeMap<String, IRect> {
    let mut out = BTreeMap::new();
    for_each_tag(svg, "class=\"uml-group-frame\"", |tag, _| {
        out.insert(
            attr_str(tag, "data-uml-group").expect("group").into(),
            rect_attrs(tag),
        );
    });
    out
}

fn parse_nodes(svg: &str) -> BTreeMap<String, IRect> {
    let (mut out, mut cur) = (BTreeMap::new(), 0);
    let m = "<desc data-uml-id=\"";
    while let Some(rel) = svg[cur..].find(m) {
        let s = cur + rel + m.len();
        let id_end = s + svg[s..].find('"').expect("id end");
        let short = svg[s..id_end]
            .rsplit("::")
            .next()
            .unwrap_or(&svg[s..id_end]);
        let rs = id_end + svg[id_end..].find("<rect class=\"uml-node").expect("rect");
        let re = rs + svg[rs..].find('>').expect("rect end");
        out.insert(short.to_string(), rect_attrs(&svg[rs..=re]));
        cur = re + 1;
    }
    out
}

fn parse_edges(svg: &str) -> Vec<RelationPolyline> {
    let mut out = Vec::new();
    for_each_tag(svg, "<polyline class=\"uml-relation\"", |tag, _| {
        let pts = attr_str(tag, "points")
            .expect("points")
            .split_whitespace()
            .map(|p| {
                let (x, y) = p.split_once(',').expect("x,y");
                (x.parse().expect("x"), y.parse().expect("y"))
            })
            .collect();
        out.push((
            attr_str(tag, "data-uml-from").expect("from").into(),
            attr_str(tag, "data-uml-to").expect("to").into(),
            pts,
        ));
    });
    out
}

fn parse_edge_label_bgs(svg: &str) -> Vec<IRect> {
    let mut out = Vec::new();
    for_each_tag(svg, "<rect class=\"uml-edge-label-bg\"", |tag, _| {
        out.push(rect_attrs(tag));
    });
    out
}

fn parse_edge_labels(svg: &str) -> Vec<(String, i32, i32)> {
    let mut out = Vec::new();
    for_each_tag(svg, "<text class=\"uml-edge-label\"", |tag, e| {
        let close = e + 1 + svg[e + 1..].find("</text>").expect("text close");
        out.push((
            svg[e + 1..close].into(),
            attr_i32(tag, "x"),
            attr_i32(tag, "y"),
        ));
    });
    out
}

fn parse_subframe_header_y(svg: &str, label: &str) -> i32 {
    let idx = svg
        .find(&format!(">{label}</text>"))
        .expect("sub-frame header");
    let s = svg[..idx].rfind("<text ").expect("text start");
    let e = s + svg[s..].find('>').expect("text end");
    attr_i32(&svg[s..=e], "y")
}

fn polyline_hits_rect(pts: &[(i32, i32)], r: IRect) -> bool {
    pts.windows(2).any(|s| {
        s[0].0.max(s[1].0) >= r.x
            && s[0].0.min(s[1].0) <= r.right()
            && s[0].1.max(s[1].1) >= r.y
            && s[0].1.min(s[1].1) <= r.bottom()
    })
}

fn pt_to_seg_dist(pt: (i32, i32), a: (i32, i32), b: (i32, i32)) -> f64 {
    let cx = pt.0.clamp(a.0.min(b.0), a.0.max(b.0)) as f64;
    let cy = pt.1.clamp(a.1.min(b.1), a.1.max(b.1)) as f64;
    ((pt.0 as f64 - cx).powi(2) + (pt.1 as f64 - cy).powi(2)).sqrt()
}

fn overlaps_f64(a: Rect, b: Rect) -> bool {
    a.max_x() > b.min_x() && b.max_x() > a.min_x() && a.max_y() > b.min_y() && b.max_y() > a.min_y()
}

fn contains_f64(outer: Rect, inner: Rect) -> bool {
    const EPS: f64 = 1e-6;
    outer.min_x() <= inner.min_x() + EPS
        && outer.min_y() <= inner.min_y() + EPS
        && inner.max_x() <= outer.max_x() + EPS
        && inner.max_y() <= outer.max_y() + EPS
}

fn assert_disjoint(groups: &BTreeMap<String, IRect>, names: &[&str], ctx: &str) {
    for (i, &a) in names.iter().enumerate() {
        for &b in &names[i + 1..] {
            assert!(
                !groups[a].overlaps(groups[b]),
                "{ctx}: '{a}' overlaps '{b}'"
            );
        }
    }
}

fn assert_fits_vb(
    vb: IRect,
    groups: &BTreeMap<String, IRect>,
    nodes: &BTreeMap<String, IRect>,
    edges: &[RelationPolyline],
) {
    for (k, r) in groups {
        assert!(vb.contains(*r), "group '{k}' ({r:?}) exceeds {vb:?}");
    }
    for (k, r) in nodes {
        assert!(
            vb.contains(r.with_3d_bevel()),
            "node '{k}' bevel exceeds {vb:?}"
        );
    }
    for (f, t, pts) in edges {
        for &(px, py) in pts {
            assert!(
                px >= vb.x && px <= vb.right() && py >= vb.y && py <= vb.bottom(),
                "edge {f}->{t} ({px},{py}) exceeds {vb:?}"
            );
        }
    }
}

#[test]
fn deployment_05_cloud_region_and_corporate_dc_are_disjoint_and_contained() {
    let src = include_str!("../docs/examples/deployment/05_three_tier_cloud_onprem.puml");
    let artifact = render_first(src);
    let scene = artifact.typed_scene().expect("deployment/05 typed scene");
    let vb = parse_viewbox(&artifact.svg);
    let groups = parse_groups(&artifact.svg);
    let nodes = parse_nodes(&artifact.svg);
    let edges = parse_edges(&artifact.svg);

    let (internet, cloud, corp) = (
        groups["Internet"],
        groups["Cloud Region (us-east-1)"],
        groups["Corporate Data Center"],
    );
    let app = groups["Cloud Region (us-east-1)::App Cluster"];
    let cache = groups["Cloud Region (us-east-1)::Cache Cluster"];
    let mq = groups["Cloud Region (us-east-1)::Message Queue"];
    let db = groups["Corporate Data Center::Database Cluster"];

    assert_disjoint(
        &groups,
        &[
            "Internet",
            "Cloud Region (us-east-1)",
            "Corporate Data Center",
        ],
        "05 top-level",
    );
    assert_disjoint(
        &groups,
        &[
            "Cloud Region (us-east-1)::App Cluster",
            "Cloud Region (us-east-1)::Cache Cluster",
            "Cloud Region (us-east-1)::Message Queue",
        ],
        "05 Cloud Region sub-frames",
    );
    assert!(
        cloud.contains(app) && cloud.contains(cache) && cloud.contains(mq) && corp.contains(db)
    );

    for (id, sub) in [
        ("LB", None),
        ("WS1", Some(app)),
        ("WS2", Some(app)),
        ("WS3", Some(app)),
        ("RP", Some(cache)),
        ("RR", Some(cache)),
        ("SQS", Some(mq)),
    ] {
        let b = nodes[id].with_3d_bevel();
        assert!(cloud.contains(b), "Cloud Region must contain {id} ({b:?})");
        if let Some(s) = sub {
            assert!(s.contains(b), "sub-frame must contain {id} ({b:?})");
        }
    }
    for (id, sub) in [
        ("VPN", None),
        ("PG1", Some(db)),
        ("PG2", Some(db)),
        ("FS", None),
        ("AD", None),
    ] {
        let b = nodes[id].with_3d_bevel();
        assert!(corp.contains(b), "Corporate DC must contain {id} ({b:?})");
        if let Some(s) = sub {
            assert!(s.contains(b), "Database Cluster must contain {id} ({b:?})");
        }
        assert!(
            !cloud.overlaps(b),
            "foreign node {id} intersects Cloud Region"
        );
    }
    for id in ["CDN", "WAF"] {
        let b = nodes[id].with_3d_bevel();
        assert!(internet.contains(b) && !cloud.overlaps(b));
    }

    for (f, t) in [("WS1", "RP"), ("WS1", "SQS"), ("RP", "RR")] {
        let pts = &edges.iter().find(|e| e.0 == f && e.1 == t).expect("edge").2;
        assert!(
            !polyline_hits_rect(pts, corp),
            "edge {f}->{t} hits Corporate DC"
        );
    }

    // B2: Zero horizontal edge segments inside any top-level dark header band [gy, gy + 40].
    for (f, t, pts) in &edges {
        for seg in pts.windows(2) {
            if seg[0].1 == seg[1].1 && seg[0].0 != seg[1].0 {
                let (x0, x1, y) = (seg[0].0.min(seg[1].0), seg[0].0.max(seg[1].0), seg[0].1);
                for h in [internet, cloud, corp] {
                    let in_bar =
                        y >= h.y && y <= h.y + DARK_HEADER_H && x1 >= h.x && x0 <= h.right();
                    assert!(
                        !in_bar,
                        "{f}->{t} horiz y={y} x=[{x0}..{x1}] in header {h:?}"
                    );
                }
            }
        }
    }

    // B3: Vertical detours of WS1->VPN and WS1->AD must be separated by >= 14px.
    let detour_x = |to: &str| -> i32 {
        edges
            .iter()
            .find(|e| e.0 == "WS1" && e.1 == to)
            .expect("WS1 edge")
            .2
            .windows(2)
            .find(|s| s[0].0 == s[1].0 && (s[1].1 - s[0].1).abs() >= 100)
            .expect("vertical detour")[0]
            .0
    };
    assert!(
        (detour_x("VPN") - detour_x("AD")).abs() >= 14,
        "detours must be >=14px apart"
    );

    // B3: Zero edge-label white-bg rects crossing Cloud Region's right border.
    for bg in parse_edge_label_bgs(&artifact.svg) {
        let crosses = bg.x < cloud.right()
            && bg.right() > cloud.right()
            && bg.bottom() > cloud.y
            && bg.y < cloud.bottom();
        assert!(
            !crosses,
            "edge-label bg {bg:?} crosses Cloud Region right x={}",
            cloud.right()
        );
    }

    // B3: `enqueue jobs` label must be closer to WS1->SQS's horizontal segment than WS1->VPN.
    let labels = parse_edge_labels(&artifact.svg);
    let (_, lx, ly) = labels
        .iter()
        .find(|(t, _, _)| t == "enqueue jobs")
        .expect("enqueue jobs");
    let sqs_pts = &edges
        .iter()
        .find(|e| e.0 == "WS1" && e.1 == "SQS")
        .unwrap()
        .2;
    let vpn_pts = &edges
        .iter()
        .find(|e| e.0 == "WS1" && e.1 == "VPN")
        .unwrap()
        .2;
    let sqs_h = sqs_pts
        .windows(2)
        .find(|s| s[0].1 == s[1].1 && s[0].0 != s[1].0)
        .unwrap();
    let d_sqs = pt_to_seg_dist((*lx, *ly), sqs_h[0], sqs_h[1]);
    let d_vpn = vpn_pts
        .windows(2)
        .map(|s| pt_to_seg_dist((*lx, *ly), s[0], s[1]))
        .fold(f64::INFINITY, f64::min);
    assert!(
        d_sqs < d_vpn,
        "enqueue jobs d_sqs={d_sqs:.1} must be < d_vpn={d_vpn:.1}"
    );

    assert_fits_vb(vb, &groups, &nodes, &edges);
    assert!(!overlaps_f64(
        scene.groups["Cloud Region (us-east-1)"].frame.bounds,
        scene.groups["Corporate Data Center"].frame.bounds
    ));
    for g in scene.groups.values() {
        assert!(contains_f64(scene.viewport, g.frame.bounds));
    }
    for n in scene.nodes.values() {
        assert!(contains_f64(scene.viewport, n.node_box.bounds));
    }
}

#[test]
fn deployment_06_kubernetes_namespaces_are_disjoint_and_compact() {
    let src = include_str!("../docs/examples/deployment/06_kubernetes_pods_containers.puml");
    let artifact = render_first(src);
    let scene = artifact.typed_scene().expect("deployment/06 typed scene");
    let vb = parse_viewbox(&artifact.svg);
    let groups = parse_groups(&artifact.svg);
    let nodes = parse_nodes(&artifact.svg);
    let edges = parse_edges(&artifact.svg);

    let k = "Kubernetes Cluster";
    let ns_fe = format!("{k}::Namespace: frontend");
    let ns_be = format!("{k}::Namespace: backend");
    let ns_da = format!("{k}::Namespace: data");
    let ns = [ns_fe.as_str(), ns_be.as_str(), ns_da.as_str()];
    assert_disjoint(&groups, &ns, "06 namespaces");

    let pod_ngx = format!("{ns_fe}::Pod: nginx-proxy");
    let pod_ra = format!("{ns_fe}::Pod: react-app");
    let pod_api = format!("{ns_be}::Pod: api-server");
    let pod_wk = format!("{ns_be}::Pod: worker");
    let pod_pg = format!("{ns_da}::StatefulSet: postgres");
    let pod_rd = format!("{ns_da}::Pod: redis");
    assert_disjoint(&groups, &[&pod_ngx, &pod_ra], "06 frontend pods");
    assert_disjoint(&groups, &[&pod_api, &pod_wk], "06 backend pods");
    assert_disjoint(&groups, &[&pod_pg, &pod_rd], "06 data pods");

    for (i, &a) in ns.iter().enumerate() {
        for &b in &ns[i + 1..] {
            assert!(!overlaps_f64(
                scene.groups[a].frame.bounds,
                scene.groups[b].frame.bounds
            ));
        }
    }

    let cluster = groups[k];
    for (name, rect) in &groups {
        if name != k {
            assert!(cluster.contains(*rect), "Cluster must contain '{name}'");
        }
    }

    // B1: Direct child Ingress Controller (IC) must sit inside Kubernetes Cluster
    // and strictly OUTSIDE every Namespace and every Pod/StatefulSet.
    let ic = nodes["IC"].with_3d_bevel();
    assert!(cluster.contains(ic), "Cluster must contain IC ({ic:?})");
    for (name, rect) in &groups {
        if name != k {
            assert!(
                !rect.overlaps(ic),
                "foreign node IC ({ic:?}) overlaps '{name}' ({rect:?})"
            );
        }
    }

    // B4: Namespace header text baseline must clear child Pod/StatefulSet top border by >= 10px.
    for (ns_label, child) in [
        ("Namespace: frontend", pod_ngx.as_str()),
        ("Namespace: backend", pod_api.as_str()),
        ("Namespace: data", pod_pg.as_str()),
    ] {
        let base_y = parse_subframe_header_y(&artifact.svg, ns_label);
        let gap = groups[child].y - base_y;
        assert!(
            gap >= 10,
            "'{ns_label}' baseline y={base_y} vs '{child}' top gap={gap}px < 10px"
        );
    }

    for (id, pod) in [
        ("NGX", pod_ngx.as_str()),
        ("SL", pod_ngx.as_str()),
        ("RB", pod_ra.as_str()),
        ("API", pod_api.as_str()),
        ("ENV", pod_api.as_str()),
        ("QC", pod_wk.as_str()),
        ("PG0", pod_pg.as_str()),
        ("PG1", pod_pg.as_str()),
        ("RS", pod_rd.as_str()),
    ] {
        assert!(groups[pod].contains(nodes[id].with_3d_bevel()));
    }

    assert_fits_vb(vb, &groups, &nodes, &edges);

    const PLANTUML_REF_AREA: f64 = 783_626.0;
    let ratio = (vb.w as f64 * vb.h as f64) / PLANTUML_REF_AREA;
    assert!(
        ratio <= 3.0,
        "deployment/06 {}x{} ({ratio:.2}x PlantUML) > 3.0x",
        vb.w,
        vb.h
    );
}

#[test]
fn deployment_nested_clusters_synthetic_general_containment() {
    let src = r#"@startuml
title Synthetic Two-Level Nested Clusters
node "Edge" {
  node "Router" as R1
}
node "Zone Alpha" {
  node "Gateway" as GW
  node "Compute Tier" {
    node "Worker A" as WA
    node "Worker B" as WB
  }
  node "Cache Tier" {
    node "Cache Primary" as CP
    node "Cache Mirror" as CM
  }
  node "Queue Tier" {
    node "Broker" as BK
  }
}
node "Zone Beta" {
  node "Tunnel" as TN
  node "Storage Tier" {
    node "Shard 1" as S1
    node "Shard 2" as S2
  }
  node "Directory" as DIR
  node "Archive" as ARC
}
R1 --> GW
GW --> WA
GW --> WB
WA --> CP
WB --> CP
CP --> CM
WA --> BK
WA --> TN
WA --> DIR
TN --> S1
S1 --> S2
@enduml
"#;
    let artifact = render_first(src);
    let scene = artifact.typed_scene().expect("synthetic typed scene");
    let vb = parse_viewbox(&artifact.svg);
    let groups = parse_groups(&artifact.svg);
    let nodes = parse_nodes(&artifact.svg);
    let edges = parse_edges(&artifact.svg);

    assert_disjoint(
        &groups,
        &["Edge", "Zone Alpha", "Zone Beta"],
        "synthetic zones",
    );
    assert_disjoint(
        &groups,
        &[
            "Zone Alpha::Compute Tier",
            "Zone Alpha::Cache Tier",
            "Zone Alpha::Queue Tier",
        ],
        "synthetic sub-tiers",
    );

    let (alpha, beta) = (groups["Zone Alpha"], groups["Zone Beta"]);
    assert!(beta.contains(groups["Zone Beta::Storage Tier"]));
    for id in ["GW", "WA", "WB", "CP", "CM", "BK"] {
        let b = nodes[id].with_3d_bevel();
        assert!(alpha.contains(b) && !beta.overlaps(b));
    }
    for id in ["TN", "S1", "S2", "DIR", "ARC"] {
        let b = nodes[id].with_3d_bevel();
        assert!(beta.contains(b) && !alpha.overlaps(b));
    }

    assert_fits_vb(vb, &groups, &nodes, &edges);

    let (sa, sb) = (
        scene.groups["Zone Alpha"].frame.bounds,
        scene.groups["Zone Beta"].frame.bounds,
    );
    assert!(!overlaps_f64(sa, sb));
    for g in scene.groups.values() {
        assert!(contains_f64(scene.viewport, g.frame.bounds));
    }
    assert!(vb.bottom() >= beta.bottom() && scene.viewport.max_y() >= sb.max_y());
}
