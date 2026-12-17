use insta::assert_snapshot;
use puml::model::{
    Participant, ParticipantRole, SequenceDocument, SequenceEvent, SequenceEventKind,
};
use puml::scene::LayoutOptions;
use puml::{
    extract_markdown_diagrams, layout, parse_with_pipeline_options, render, FrontendSelection,
    ParsePipelineOptions,
};
use std::collections::HashSet;

const MESSAGE_LABEL_LINE_GAP: i32 = 16;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn docs_example(path: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/docs/examples/{path}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn render_svg_is_deterministic_for_same_input() {
    let src = fixture("e2e/deterministic_sequence.puml");
    let first = puml::render_source_to_svg(&src).expect("first render should succeed");
    let second = puml::render_source_to_svg(&src).expect("second render should succeed");

    assert_eq!(first, second, "render output should be deterministic");
    assert_snapshot!("render_svg_is_deterministic_for_same_input", first);
}

#[test]
fn render_svg_pragma_teoz_boundary_keeps_sequence_render_output_stable() {
    let base = "@startuml\nparticipant A\nparticipant B\nA -> B: hello\n@enduml\n";
    let with_pragma =
        "@startuml\n!pragma teoz true\nparticipant A\nparticipant B\nA -> B: hello\n@enduml\n";

    let base_svg = puml::render_source_to_svg(base).expect("base render");
    let pragma_svg = puml::render_source_to_svg(with_pragma).expect("pragma render");

    assert_eq!(base_svg, pragma_svg);
}

#[test]
fn render_core_uml_broad_partials_surface_expected_labels() {
    let cases = [
        (
            "class",
            "@startuml\ninterface Gateway\nabstract class Shape\nGateway -[#blue,dashed]-> Shape : adapts\n@enduml\n",
            // Wave 3 renderer now uses Unicode guillemets («»), not HTML-escaped angle pairs
            vec!["Gateway", "\u{00ab}interface\u{00bb}", "Shape", "adapts"],
        ),
        (
            "object",
            "@startuml\nmap Settings {\n  theme => light\n}\nobject Runtime\nSettings --> Runtime : configures\n@enduml\n",
            vec![
                "Settings",
                "theme",
                "light",
                "configures",
            ],
        ),
        (
            "usecase",
            "@startuml\nactor Customer as C\nusecase (Login) as UC1\nC ..> UC1 : <<include>>\n@enduml\n",
            vec!["Customer", "Login", "&lt;&lt;include&gt;&gt;"],
        ),
        (
            "activity",
            "@startuml\nstart\nswitch (kind?)\ncase (A)\n:Do A;\nendswitch\nsplit\n:one;\nsplit again\n:two;\nend split\nlabel retry\ngoto retry\nbackward: retry path;\nkill\n@enduml\n",
            // Wave 3-D (#533) suppresses "(else) A" and "branch 2" canvas literals;
            // verify the content and control-flow nodes that are still rendered
            vec![
                "switch kind?",
                "Do A",
                "goto retry",
                "backward retry path",
            ],
        ),
        (
            "state",
            "@startuml\nstate Waiting as W\nstate Choice <<choice>>\nstate Done <<end>>\n[*] --> W : begin\nW --> Choice : choose\nChoice --> Done : ok\n@enduml\n",
            vec!["Waiting", "begin", "choose", "ok"],
        ),
    ];

    for (name, src, expected) in cases {
        let svg = puml::render_source_to_svg(src).unwrap_or_else(|err| {
            panic!("{name} broad partial should render, got {}", err.message)
        });
        for needle in expected {
            assert!(
                svg.contains(needle),
                "{name} render should contain `{needle}`"
            );
        }
    }
}

#[test]
fn render_core_uml_nested_scopes_lollipops_and_relation_annotations() {
    let class_src = "@startuml\nskinparam ArrowColor #225588\nset namespaceSeparator .\npackage Domain {\n  namespace Core {\n    class Api\n    class Repo\n    Api \"1\" -[#green,dashed,thickness=3]-> \"0..*\" Repo : owns:cache\n  }\n}\n@enduml\n";
    let class_svg = puml::render_source_to_svg(class_src).expect("class scope render");
    assert!(class_svg.contains("Domain.Core.Api"));
    assert!(class_svg.contains("Domain.Core.Repo"));
    assert!(class_svg.contains("owns:cache"));
    assert!(class_svg.contains("0..*"));
    assert!(class_svg.contains("#008000"));
    assert!(class_svg.contains("stroke-dasharray"));

    let component_src = "@startuml\nskinparam ComponentArrowColor #884400\nnamespace Edge {\n  component API\n  interface Orders\n  API --() Orders : provides\n}\n@enduml\n";
    let component_svg = puml::render_source_to_svg(component_src).expect("component scope render");
    assert!(component_svg.contains("Edge::API"));
    assert!(component_svg.contains("Edge::Orders"));
    assert!(component_svg.contains("provides"));
    assert!(component_svg.contains("uml-lollipop"));
    assert!(component_svg.contains("#884400"));
}

#[test]
fn render_component_style_oracle_slice_exposes_relation_dom_semantics() {
    let src = fixture("families/valid_component_style_oracle_slice.puml");
    let svg = puml::render_source_to_svg(&src).expect("component style oracle slice should render");
    let lines = parse_svg_lines(&svg);

    let publishes = lines
        .iter()
        .find(|line| {
            line.from.as_deref() == Some("Edge::api") && line.to.as_deref() == Some("Edge::orders")
        })
        .unwrap_or_else(|| panic!("missing styled api -> orders relation in {lines:#?}"));
    assert_eq!(publishes.stroke, "#dc2626");
    assert_eq!(publishes.stroke_width, 4);
    assert_eq!(publishes.dash.as_deref(), Some("5 3"));
    assert_eq!(publishes.direction.as_deref(), Some("right"));
    assert!(
        publishes.x2 > publishes.x1,
        "right-directed relation should progress left-to-right: {publishes:?}"
    );
    assert_eq!(
        publishes.y1, publishes.y2,
        "same-row right-directed relation should stay horizontal: {publishes:?}"
    );
    assert!(
        publishes
            .relation_style
            .as_deref()
            .is_some_and(|style| style.contains("color:#dc2626")
                && style.contains("dashed")
                && style.contains("thickness:4")),
        "styled relation should publish color/dash/thickness metadata: {publishes:?}"
    );
    let marker_end = publishes
        .marker_end
        .as_deref()
        .expect("styled arrow relation should have an end marker");
    assert!(
        marker_end.starts_with("url(#uml-rel-"),
        "colored relation should use a per-relation marker: {marker_end}"
    );
    let marker_id = marker_end
        .strip_prefix("url(#")
        .and_then(|value| value.strip_suffix(')'))
        .expect("marker url should contain an id");
    assert!(
        svg.contains(&format!("id=\"{marker_id}\""))
            && svg.contains(&format!("stroke=\"{}\"", publishes.stroke)),
        "colored marker def should be emitted with the relation stroke"
    );

    let hidden = lines
        .iter()
        .find(|line| {
            line.from.as_deref() == Some("Edge::orders")
                && line.to.as_deref() == Some("Edge::https")
        })
        .unwrap_or_else(|| panic!("missing hidden orders -> https relation in {lines:#?}"));
    assert_eq!(hidden.visibility.as_deref(), Some("hidden"));
    assert!(
        hidden
            .relation_style
            .as_deref()
            .is_some_and(|style| style.contains("hidden")),
        "hidden relation should publish hidden metadata: {hidden:?}"
    );

    let port = parse_svg_rect_tags(&svg)
        .into_iter()
        .find(|tag| parse_svg_attr(tag, "data-uml-port-direction").as_deref() == Some("in"))
        .expect("portin node should expose port direction metadata");
    assert_eq!(parse_svg_attr(port, "fill").as_deref(), Some("#dbeafe"));

    let lollipops = parse_svg_circles(&svg)
        .into_iter()
        .filter(|circle| circle.class.as_deref() == Some("uml-lollipop"))
        .collect::<Vec<_>>();
    assert!(
        lollipops.iter().any(|circle| circle.stroke == "#0f766e"),
        "lollipop endpoint should inherit styled relation stroke: {lollipops:#?}"
    );
}

#[test]
fn render_mixed_graph_registry_fixture_routes_class_usecase_and_deployment_nodes() {
    let src = fixture("families/valid_mixed_graph_registry.puml");
    let parsed = puml::parse(&src).expect("mixed graph fixture should parse");
    assert_eq!(parsed.kind, puml::ast::DiagramKind::Deployment);

    let model = puml::normalize_family(parsed).expect("mixed graph fixture should normalize");
    let puml::model::NormalizedDocument::Family(family) = model else {
        panic!("mixed graph fixture should normalize as a family graph");
    };

    assert!(family.nodes.iter().any(|node| {
        matches!(node.kind, puml::model::FamilyNodeKind::Class) && node.name == "Order"
    }));
    assert!(family.nodes.iter().any(|node| {
        matches!(node.kind, puml::model::FamilyNodeKind::UseCaseDeployment)
            && node.name == "Checkout"
    }));
    assert!(family.nodes.iter().any(|node| {
        matches!(node.kind, puml::model::FamilyNodeKind::Database) && node.name == "DB"
    }));

    let svg = puml::render_family_document_svg(&family);
    for label in ["API", "Order", "Checkout", "DB"] {
        assert!(
            svg.contains(label),
            "mixed graph render should include `{label}`"
        );
    }
}

#[test]
fn render_activity_if_else_branches_use_distinct_columns() {
    let svg = puml::render_source_to_svg(include_str!(
        "../docs/examples/activity/02_if_then_else.puml"
    ))
    .expect("activity if/else example should render");
    assert!(
        !svg.contains("(else) no"),
        "else control-flow marker must not render as a literal text node"
    );
    assert!(
        !svg.contains("(endif)"),
        "endif control-flow marker must not render as a literal text node"
    );
    let texts = parse_svg_texts(&svg);
    let text_x = |needle: &str| -> i32 {
        texts
            .iter()
            .find(|text| text.text == needle)
            .unwrap_or_else(|| panic!("missing text `{needle}`"))
            .x
    };

    let then_x = text_x("Return 200");
    let else_x = text_x("Return 401");
    assert_ne!(
        then_x, else_x,
        "then and else actions should occupy distinct branch columns"
    );
    assert!(
        else_x > then_x,
        "else branch should be horizontally offset from the then branch"
    );
}

#[test]
fn render_activity_nested_if_else_reserves_outer_else_column_after_inner_branch() {
    let svg =
        puml::render_source_to_svg(include_str!("../docs/examples/activity/03_nested_if.puml"))
            .expect("nested activity if/else example should render");
    let texts = parse_svg_texts(&svg);
    let text_x = |needle: &str| -> i32 {
        texts
            .iter()
            .find(|text| text.text == needle)
            .unwrap_or_else(|| panic!("missing text `{needle}`"))
            .x
    };

    let execute_x = text_x("Execute");
    let inner_else_x = text_x("Return 403");
    let outer_else_x = text_x("Return 400");
    let branch_xs = HashSet::from([execute_x, inner_else_x, outer_else_x]);

    assert!(
        branch_xs.len() >= 3,
        "nested if/else should use separate columns for then, inner else, and outer else: {branch_xs:?}"
    );
    assert!(
        execute_x < inner_else_x && inner_else_x < outer_else_x,
        "outer else should be placed beyond the inner else branch"
    );
}

#[test]
fn render_sequence_decorated_arrows_and_teoz_boundary_stay_deterministic() {
    let src = "@startuml\n!pragma teoz true\nparticipant A\nparticipant B\nA -[#red,dashed]> B : styled\nB ->[#blue,dashed]> A : open styled\nB -[hidden]-> A : hidden\n@enduml\n";
    let svg = puml::render_source_to_svg(src).expect("decorated sequence render");

    assert!(svg.contains("styled"));
    assert!(svg.contains("open styled"));
    assert!(svg.contains("hidden"));
    assert!(svg.contains("<polygon points=\""));
    assert!(svg.contains("<polyline points=\""));
    assert!(svg.contains("stroke=\"#ff0000\""));
    assert!(svg.contains("stroke=\"#0000ff\""));
    assert!(svg.contains("stroke-dasharray=\"6 4\""));
    assert!(svg.contains("class=\"sequence-message-line sequence-message-line-colored sequence-message-line-dashed\""));
    assert!(svg.contains("data-sequence-message-style=\"color dashed\""));
    assert!(svg.contains("visibility=\"hidden\""));
}

#[test]
fn render_sequence_plantuml_line_style_arrow_payloads() {
    let src = r##"@startuml
participant A
participant B
A -[#DodgerBlue;line.dotted;line.thickness=4]>> B : semicolon style
B -[line.dashed;line.hidden]-> A : hidden dashed
@enduml
"##;
    let svg = puml::render_source_to_svg(src).expect("line-style sequence arrows render");

    // Labels may wrap across two lines in density-retuned slots (80px wide).
    // Check for individual label words rather than the full phrase.
    assert!(
        svg.contains("semicolon"),
        "label word 'semicolon' must appear"
    );
    assert!(svg.contains(">style<"), "label word 'style' must appear");
    assert!(svg.contains("stroke=\"#1e90ff\""));
    assert!(svg.contains("stroke-width=\"4\""));
    assert!(svg.contains("stroke-dasharray=\"2 4\""));
    assert!(svg.contains(
        "class=\"sequence-message-line sequence-message-line-colored sequence-message-line-dotted sequence-message-line-thick\""
    ));
    assert!(svg.contains("data-sequence-message-style=\"color dotted thickness\""));
    assert!(
        svg.contains("hidden") && svg.contains("dashed"),
        "label words 'hidden' and 'dashed' must both appear"
    );
    assert!(svg.contains(
        "class=\"sequence-message-line sequence-message-line-dashed sequence-message-line-hidden\""
    ));
    assert!(svg.contains("data-sequence-message-style=\"dashed hidden\""));
    assert!(svg.contains("visibility=\"hidden\""));
}

#[test]
fn render_sequence_rare_arrow_styles_and_note_positions() {
    let src = fixture("arrows/valid_rare_arrow_styles.puml");
    let svg = puml::render_source_to_svg(&src).expect("rare arrow styles render");

    assert!(svg.contains("stroke-width=\"3\""));
    assert!(svg.contains("stroke-width=\"5\""));
    assert!(svg.contains("stroke-dasharray=\"2 4\""));
    assert!(svg.contains("<polyline points=\""));
    assert!(svg.contains("top note"));
    assert!(svg.contains("bottom note"));
    assert_snapshot!("render_sequence_rare_arrow_styles_and_note_positions", svg);
}

#[test]
fn render_sequence_slanted_arrow_heads_are_distinct() {
    let src = fixture("arrows/valid_arrow_variant_tokenization.puml");
    let svg = puml::render_source_to_svg(&src).expect("slanted arrow styles render");

    assert!(svg.contains("sequence-arrow-head-slash"));
    assert!(svg.contains("sequence-arrow-head-backslash"));
    assert!(
        !svg.contains("<polygon points=\""),
        "slanted half-head arrows should not fall back to filled triangle heads"
    );
}

#[test]
fn render_sequence_bidirectional_arrows_stay_single_row_with_double_heads() {
    let src = "@startuml\nparticipant A\nparticipant B\nA <-> B : sync bidi\nA <--> B : dashed bidi\n@enduml\n";
    let svg = puml::render_source_to_svg(src).expect("bidirectional sequence arrows render");

    assert_eq!(svg.matches(">sync bidi</text>").count(), 1);
    assert_eq!(svg.matches(">dashed bidi</text>").count(), 1);
    assert_eq!(svg.matches("<polygon points=\"").count(), 4);
    assert!(
        svg.contains("stroke-dasharray=\"6 4\""),
        "dashed bidirectional arrow should preserve its dashed stroke"
    );
}

#[test]
fn render_sequence_dotted_parallel_edges_share_teoz_row_deterministically() {
    let src = fixture("arrows/valid_dotted_parallel_sequence_edges.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    assert_eq!(scene.messages.len(), 3);
    assert_eq!(
        scene.messages[0].y, scene.messages[1].y,
        "PlantUML `&` parallel message should share the previous row"
    );
    assert!(
        scene.messages.iter().all(|message| message.style.dotted),
        "dot-arrow syntax and dotted style should both reach layout"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains("P-01 dotted"));
    assert!(svg.contains("compatibility"));
    assert!(svg.contains("P-02 parallel"));
    assert!(svg.contains("dotted styled"));
    assert!(svg.contains("stroke-dasharray=\"2 4\""));
    assert_snapshot!(
        "render_sequence_dotted_parallel_edges_share_teoz_row_deterministically",
        svg
    );
}

#[test]
fn render_sequence_teoz_overlapping_parallel_routes_get_distinct_lanes() {
    let src = fixture("arrows/valid_teoz_overlapping_routes.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    assert!(doc.teoz);
    let scene = layout::layout(&doc, LayoutOptions::default());

    assert_eq!(scene.messages.len(), 5);
    let shared_row_y = scene.messages[0].y;
    assert!(
        scene.messages[..4]
            .iter()
            .all(|message| message.y == shared_row_y),
        "Teoz `&` messages stay attached to the initiating row"
    );
    let route_lanes = scene.messages[..4]
        .iter()
        .map(|message| message.route_y)
        .collect::<HashSet<_>>();
    assert_eq!(
        route_lanes.len(),
        4,
        "overlapping Teoz messages should not collapse onto one rendered route"
    );
    assert!(
        scene.messages[4].y > *route_lanes.iter().max().unwrap(),
        "the following row should clear the routed parallel lanes"
    );

    let svg = render::render_svg(&scene);
    // Density retune may wrap multi-word labels onto separate tspans; assert per-word presence.
    for word in ["duplicate", "route", "self", "audit", "labels", "readable"] {
        assert!(svg.contains(word), "expected label word not found: {word}");
    }
    assert_snapshot!(
        "render_sequence_teoz_overlapping_parallel_routes_get_distinct_lanes",
        svg
    );
}

#[test]
fn render_sequence_teoz_response_below_arrow_keeps_reply_label_under_dashed_route() {
    let src = fixture("arrows/valid_teoz_response_below_arrow.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    assert!(doc.teoz);
    assert!(doc.style.response_message_below_arrow);
    assert_eq!(doc.style.message_align, puml::theme::MessageAlign::Center);

    let scene = layout::layout(&doc, LayoutOptions::default());
    assert_eq!(scene.messages.len(), 4);
    assert_eq!(
        scene.messages[0].y, scene.messages[1].y,
        "teoz `&` message should share the initiating row"
    );
    assert_eq!(
        scene.messages[1].y, scene.messages[2].y,
        "multiple teoz `&` messages should stay on the initiating row"
    );
    assert!(
        scene.messages[3].arrow.contains("--"),
        "final message should remain a dashed response arrow"
    );

    let note = scene
        .notes
        .iter()
        .find(|note| note.text.contains("shared routing context"))
        .expect("note across should reach layout");
    let first = scene.participants.first().expect("first participant");
    let last = scene.participants.last().expect("last participant");
    assert_eq!(note.x, first.x);
    assert!(
        note.width >= (last.x + last.width) - first.x,
        "note across should span the participant range"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains("stroke=\"#ff0000\""));
    assert!(svg.contains("stroke-dasharray=\"6 4\""));
    assert!(svg.contains("shared routing context"));
    let texts = parse_svg_texts(&svg);
    let reply_label = texts
        .iter()
        .find(|text| text.text == "crossing result")
        .expect("response label should render");
    assert!(
        reply_label.y > scene.messages[3].route_y,
        "ResponseMessageBelowArrow should put dashed response labels below the arrow"
    );
}

#[test]
fn render_sequence_self_call_keeps_visible_arrowhead_after_groups_and_dividers() {
    for fixture_name in [
        "docs/examples/sequence/17_all_groups.puml",
        "docs/examples/sequence/23_dividers.puml",
    ] {
        let src =
            std::fs::read_to_string(format!("{}/{}", env!("CARGO_MANIFEST_DIR"), fixture_name))
                .expect("fixture");
        let ast = puml::parse(&src).expect("parse");
        let doc = puml::normalize(ast).expect("normalize");
        let scene = layout::layout(&doc, LayoutOptions::default());
        let svg = render::render_svg(&scene);

        assert!(
            svg.contains("<path d=\"M "),
            "self-call loop path should render in {fixture_name}"
        );

        let self_loops = scene
            .messages
            .iter()
            .filter(|message| {
                message.from_id == message.to_id
                    && message.from_virtual.is_none()
                    && message.to_virtual.is_none()
            })
            .collect::<Vec<_>>();
        assert!(
            !self_loops.is_empty(),
            "expected at least one self-loop message in {fixture_name}"
        );
        assert!(
            self_loops.iter().any(|message| {
                let tip_x = message.x1;
                let tip_y = message.route_y + 32;
                let base_x = tip_x + 8;
                let polygon = format!(
                    "<polygon points=\"{tip_x},{tip_y} {base_x},{} {base_x},{}\"",
                    tip_y - 5,
                    tip_y + 5
                );
                svg.contains(&polygon)
            }),
            "self-call arrowhead should remain visible in {fixture_name}"
        );
    }
}

/// Regression test for #765: divider mid-diagram must not cause footboxes to
/// overlap the self-loop U-shape drawn below the cleanup self-message.
/// The footbox y must be strictly greater than the bottom of the self-loop
/// (self-loop y + 32 = the rendered loop drop).
#[test]
fn regression_765_divider_mid_sequence_footbox_clears_self_loop() {
    let src = std::fs::read_to_string(format!(
        "{}/docs/examples/sequence/23_dividers.puml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let self_loop = scene
        .messages
        .iter()
        .find(|m| m.from_id == m.to_id)
        .expect("23_dividers.puml must contain a self-loop (Alice -> Alice: cleanup)");
    let self_loop_bottom = self_loop.y + 32; // must match SELF_LOOP_DROP in layout.rs

    for footbox in &scene.footboxes {
        assert!(
            footbox.y > self_loop_bottom,
            "footbox '{}' y={} must be strictly below self-loop bottom={} (issue #765: participant header duplicated by divider)",
            footbox.id,
            footbox.y,
            self_loop_bottom,
        );
    }
}

#[test]
fn render_sequence_theme_sunlust_else_separator_clears_self_loop_and_keeps_arrowheads() {
    let src = std::fs::read_to_string(format!(
        "{}/docs/examples/themes/theme_sunlust.puml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let success = scene
        .messages
        .iter()
        .find(|message| message.label.as_deref() == Some("log success"))
        .expect("success self-call");
    let error = scene
        .messages
        .iter()
        .find(|message| message.label.as_deref() == Some("log error"))
        .expect("error self-call");
    let alt = scene
        .groups
        .iter()
        .find(|group| group.kind.eq_ignore_ascii_case("alt"))
        .expect("alt group");
    let separator = alt
        .separators
        .iter()
        .find(|separator| separator.label.as_deref() == Some("else error"))
        .expect("else separator");

    assert!(
        separator.y >= success.route_y + 32 + 14,
        "else separator should reserve enough clearance above the divider label after a self-loop"
    );

    let svg = render::render_svg(&scene);
    for message in [success, error] {
        let tip_y = message.route_y + 32;
        let head = format!(
            "<polygon points=\"{},{} {},{} {},{}\"",
            message.x1,
            tip_y,
            message.x1 + 8,
            tip_y - 5,
            message.x1 + 8,
            tip_y + 5
        );
        assert!(
            svg.contains(&head),
            "self-call arrowhead should remain visible for {}",
            message.label.as_deref().unwrap_or("self-call")
        );
    }
    assert!(svg.contains(">else error</text>"));
}

#[test]
fn render_sequence_ref_over_keeps_followup_response_label_below_box() {
    let src = docs_example("sequence/22_ref_over.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let ref_box = scene
        .groups
        .iter()
        .find(|group| group.kind.eq_ignore_ascii_case("ref"))
        .expect("ref group");
    let response = scene
        .messages
        .iter()
        .find(|message| message.label.as_deref() == Some("response"))
        .expect("response message");
    let response_label_top = response.route_y - 8;

    assert!(
        response_label_top > ref_box.y + ref_box.height,
        "response label should clear the bottom of the ref box"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains(">response</text>"));
    assert!(svg.contains(">ref</text>"));
}

#[test]
fn render_sequence_ref_fragment_uses_header_row_without_participant_text() {
    let src = docs_example("sequence/08_ref.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let svg = render::render_svg(&scene);
    // Verify the "ref" fragment polygon header is present (exact coords depend on
    // density-retune slot widths; check structure rather than coordinates).
    assert!(
        svg.contains("<polygon points="),
        "ref fragment must have a polygon header element"
    );
    assert!(svg.contains(">ref</text>"));
    // "over Alice, Bob" is the placement spec and must NOT appear as rendered text —
    // it was a rendering bug (commit 5feb5d9a fixed it). Only the body content
    // (Authentication Flow, See diagram AUTH-01) should be present.
    assert!(
        !svg.contains(">over Alice, Bob</text>"),
        "ref placement spec 'over Alice, Bob' must not leak into rendered SVG text"
    );
    assert!(svg.contains(">Authentication Flow</text>"));
    assert!(svg.contains(">See diagram AUTH-01</text>"));
}

#[test]
fn render_sequence_box_groups_wrap_declared_participants() {
    let src = docs_example("sequence/09_box.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let frontend = scene
        .groups
        .iter()
        .find(|group| group.kind == "box" && group.label.as_deref() == Some("Frontend"))
        .expect("frontend group");
    let backend = scene
        .groups
        .iter()
        .find(|group| group.kind == "box" && group.label.as_deref() == Some("Backend"))
        .expect("backend group");
    let browser = scene
        .participants
        .iter()
        .find(|participant| participant.id == "Browser")
        .expect("Browser");
    let react_app = scene
        .participants
        .iter()
        .find(|participant| participant.id == "ReactApp")
        .expect("ReactApp");
    let api = scene
        .participants
        .iter()
        .find(|participant| participant.id == "API")
        .expect("API");
    let db = scene
        .participants
        .iter()
        .find(|participant| participant.id == "DB")
        .expect("DB");

    assert!(frontend.x <= browser.x);
    assert!(frontend.x + frontend.width >= react_app.x + react_app.width);
    assert!(backend.x <= api.x);
    assert!(backend.x + backend.width >= db.x + db.width);
    assert_eq!(frontend.color.as_deref(), Some("#e0f2fe"));
    assert_eq!(backend.color.as_deref(), Some("#fde68a"));

    let svg = render::render_svg(&scene);
    assert!(svg.contains("class=\"sequence-participant-group\""));
    assert!(svg.contains("fill=\"#e0f2fe\""));
    assert!(svg.contains("fill=\"#fde68a\""));
    assert!(svg.contains(">Frontend</text>"));
    assert!(svg.contains(">Backend</text>"));
}

#[test]
fn render_sequence_parity_slice_places_rich_parallel_and_multitarget_notes() {
    let src = fixture("e2e/sequence_parity_vertical_slice.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    assert_eq!(scene.messages.len(), 4);
    assert_eq!(
        scene.messages[0].y, scene.messages[1].y,
        "teoz parallel message should share the initiating row"
    );
    assert_eq!(
        scene.messages[1].y, scene.messages[2].y,
        "multiple parallel messages should remain on the same teoz row"
    );
    assert!(
        scene.messages[3].y > scene.messages[0].y + LayoutOptions::default().message_row_height,
        "parallel labels should reserve deterministic space before the next row"
    );

    let note = scene
        .notes
        .iter()
        .find(|note| note.text.contains("span **multi** target"))
        .expect("multi-target note");
    let a = scene
        .participants
        .iter()
        .find(|participant| participant.id == "A")
        .expect("participant A");
    let c = scene
        .participants
        .iter()
        .find(|participant| participant.id == "C")
        .expect("participant C");
    assert_eq!(note.x, a.x);
    assert!(
        note.width >= (c.x + c.width) - a.x,
        "note over A,C should span the participant range"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains("REQ-007"));
    assert!(svg.contains("REQ-009"));
    assert!(svg.contains("REQ-011"));
    assert!(svg.contains("font-weight=\"bold\""));
    assert!(svg.contains("font-style=\"italic\""));
    assert!(svg.contains("fill=\"#008800\""));
    assert!(svg.contains("xlink:href=\"https://example.com\""));
    assert!(svg.contains("sequence-arrow-head-slash"));
    assert!(svg.contains("sequence-arrow-head-backslash"));
    assert!(svg.contains("<circle"));
    assert!(svg.contains("span "));
}

#[test]
fn render_sequence_notes_fixture_keeps_leftmost_over_note_centered_with_canvas_padding() {
    let src = std::fs::read_to_string(format!(
        "{}/docs/examples/sequence/07_notes.puml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("fixture");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let options = LayoutOptions::default();
    let scene = layout::layout(&doc, options);

    let alice = scene
        .participants
        .iter()
        .find(|participant| participant.id == "Alice")
        .expect("participant Alice");
    let note = scene
        .notes
        .iter()
        .find(|note| note.text.contains("client received"))
        .expect("leftmost over note");

    assert_eq!(note.x, options.margin);
    assert_eq!(
        note.x + (note.width / 2),
        alice.x + (alice.width / 2),
        "note over Alice should stay centered on Alice after preserving left canvas padding"
    );
    assert!(
        alice.x > options.margin,
        "leftmost participant should shift right when needed to preserve note centering"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains(">client received</text>"));
}

#[test]
fn render_sequence_advanced_wave_autonumber_spacing_and_rare_heads() {
    let src = fixture("e2e/sequence_advanced_wave_autonumber_spacing.puml");
    let ast = puml::parse(&src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    assert!(doc.style.sequence_message_span);
    let scene = layout::layout(&doc, LayoutOptions::default());

    assert_eq!(scene.messages.len(), 5);
    assert_eq!(
        scene.messages[0].y, scene.messages[1].y,
        "ampersand teoz-ish parallel messages should share a row"
    );
    assert!(
        scene.messages[3].y - scene.messages[2].y
            >= LayoutOptions::default().message_row_height * 3,
        "explicit |||80||| spacer should reserve multiple deterministic rows"
    );
    assert!(
        scene.groups.iter().any(|group| group.kind == "ref"
            && group.width >= LayoutOptions::default().participant_spacing * 2),
        "ref over A,C should span the participant range"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains("1.02:003 long label"));
    assert!(svg.contains("3.02:007 increment-first"));
    assert!(svg.contains("data-sequence-arrow-end=\"circle\""));
    assert!(svg.contains("data-sequence-arrow-end=\"cross\""));
    assert!(svg.contains("sequence-arrow-head-slash"));
    assert!(svg.contains("sequence-arrow-head-backslash"));
    assert!(svg.contains("stroke=\"#1e90ff\""));
    assert!(svg.contains("stroke-width=\"4\""));
    assert!(svg.ends_with("</svg>"));
}

#[test]
fn render_sequence_ref_over_implicit_participant_extends_span() {
    let src = "@startuml\n\
title Ref Over Multiple Participants\n\
Alice -> Bob: request\n\
ref over Alice, Bob, Charlie\n\
  See authentication flow\n\
  in diagram AUTH-001\n\
end ref\n\
Bob --> Alice: response\n\
@enduml\n";
    let ast = puml::parse(src).expect("parse");
    let doc = puml::normalize(ast).expect("normalize");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let participant_ids = scene
        .participants
        .iter()
        .map(|participant| participant.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(participant_ids, vec!["Alice", "Bob", "Charlie"]);

    let alice = scene
        .participants
        .iter()
        .find(|participant| participant.id == "Alice")
        .expect("Alice participant");
    let charlie = scene
        .participants
        .iter()
        .find(|participant| participant.id == "Charlie")
        .expect("Charlie participant");
    let reference = scene
        .groups
        .iter()
        .find(|group| group.kind == "ref")
        .expect("ref group");

    // After PR #1311 (#1295 fix): ref-over rect now applies a small margin past the
    // leftmost/rightmost participant edges so the rounded corners don't clip labels.
    // The exact margin is clamped to the canvas edge so when the leftmost participant
    // sits at `options.margin`, x stays >= options.margin - REF_OVER_MARGIN. Assert
    // structurally: the rect must ENCLOSE both participants (with up to REF_OVER_MARGIN
    // of extra padding), not exact equality.
    const REF_OVER_MARGIN: i32 = 4;
    assert!(
        reference.x <= alice.x,
        "ref.x ({}) should not start right of alice.x ({})",
        reference.x,
        alice.x,
    );
    assert!(
        reference.x + reference.width >= charlie.x + charlie.width,
        "ref right edge ({}) should not stop before charlie right edge ({})",
        reference.x + reference.width,
        charlie.x + charlie.width,
    );
    assert!(
        (alice.x - reference.x) <= REF_OVER_MARGIN,
        "ref.x should be within REF_OVER_MARGIN of alice.x (got {} vs {})",
        reference.x,
        alice.x,
    );

    let svg = render::render_svg(&scene);
    assert!(
        svg.matches(">Charlie</text>").count() >= 2,
        "Charlie should render in both the top and bottom participant rows"
    );
}

#[test]
fn render_sequence_lifecycle_shortcuts_have_visible_markers() {
    let src = fixture("lifecycle/valid_shortcuts_expansion.puml");
    let svg = puml::render_source_to_svg(&src).expect("lifecycle shortcut render");

    assert!(
        svg.contains("class=\"sequence-activation\""),
        "activation bars should render for ++ shortcut"
    );
    assert!(
        svg.contains("class=\"sequence-create\""),
        "create markers should render for create/**"
    );
    assert!(
        svg.contains("class=\"sequence-destroy\""),
        "destroy markers should render for !!"
    );
}

#[test]
fn render_sequence_participant_order_controls_lifeline_placement() {
    let src = "@startuml\nparticipant Last order 30\nparticipant Middle order 20\nparticipant First order 10\nFirst -> Last : ordered\n@enduml\n";
    let doc = puml::parse(src).expect("parse");
    let model = puml::normalize(doc).expect("normalize");
    let scene = layout::layout(&model, LayoutOptions::default());

    let ids = scene
        .participants
        .iter()
        .map(|p| p.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, vec!["First", "Middle", "Last"]);

    let first_x = scene
        .participants
        .iter()
        .find(|p| p.id == "First")
        .expect("First participant")
        .x;
    let last_x = scene
        .participants
        .iter()
        .find(|p| p.id == "Last")
        .expect("Last participant")
        .x;
    assert!(
        first_x < last_x,
        "participant order should affect x placement"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains("ordered"));
    assert_snapshot!(
        "render_sequence_participant_order_controls_lifeline_placement",
        svg
    );
}

#[test]
fn render_sequence_explicit_lifecycle_has_activation_and_destroy_marker() {
    let src = fixture("lifecycle/valid_create_activate_destroy.puml");
    let svg = puml::render_source_to_svg(&src).expect("explicit lifecycle render");

    assert!(svg.contains("data-participant=\"Worker\""));
    assert!(svg.contains("class=\"sequence-activation\""));
    assert!(svg.contains("class=\"sequence-create\""));
    assert!(svg.contains("class=\"sequence-destroy\""));
}

#[test]
fn render_svg_contains_expected_structure() {
    let src = fixture("e2e/deterministic_sequence.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(svg.starts_with("<svg "));
    assert!(svg.contains("xmlns=\"http://www.w3.org/2000/svg\""));
    assert!(svg.contains("<rect width=\"100%\" height=\"100%\" fill=\"white\"/>"));
    assert!(svg.contains("stroke-dasharray=\"6 4\""));
    assert!(svg.contains("<polygon points=\""));
    assert!(svg.ends_with("</svg>"));
}

#[test]
fn render_svg_applies_autonumber_restart_step_and_format_subset() {
    let src = fixture("structure/valid_autonumber_restart_step_format.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    for expected in [
        "[010] first",
        "[015] second",
        "unnumbered",
        "R-20 resumed",
        "S-03 restarted",
    ] {
        assert!(
            svg.contains(expected),
            "expected autonumber label not found: {expected}"
        );
    }
    assert!(!svg.contains("20 unnumbered"));
}

#[test]
fn render_svg_applies_autonumber_off_and_resume_edges() {
    let src = fixture("structure/valid_autonumber_off_resume_edges.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    // Density retune may wrap "<id> <label>" pairs onto separate tspans; assert label tokens individually.
    for expected in [
        "ID-07",
        "first",
        "gap",
        "R-10",
        "resumed-default-",
        "step",
        "R-13",
        "resumed-new-step",
    ] {
        assert!(
            svg.contains(expected),
            "expected autonumber label not found: {expected}"
        );
    }
    // "resumed-default-step" may wrap at narrow width; check prefix and suffix separately.
    assert!(
        svg.contains("resumed-default"),
        "expected autonumber label prefix 'resumed-default' not found"
    );
    assert!(!svg.contains("ID-10 gap"));
}

#[test]
fn render_svg_applies_dotted_autonumber_and_hash_padding() {
    let src = fixture("structure/valid_autonumber_dotted_and_hash_padding.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    // Density retune may wrap "<id> <label>" pairs onto separate tspans; assert tokens individually.
    for expected in [
        "1.02.003",
        "dotted-start",
        "1.02.004",
        "dotted-next",
        "ID-007",
        "hash-padded",
        "ID-009 hash-next",
        "plain-gap",
        "R-011",
        "resume-hash-step",
    ] {
        assert!(
            svg.contains(expected),
            "expected autonumber label not found: {expected}"
        );
    }
    assert!(!svg.contains("ID-011 plain-gap"));
}

#[test]
fn render_svg_rejects_invalid_source() {
    let src = fixture("errors/invalid_plain.txt");
    let err = puml::render_source_to_svg(&src);
    assert!(err.is_err(), "invalid source should fail render");
}

#[test]
fn render_svg_output_avoids_active_content_patterns() {
    let src = fixture("e2e/deterministic_sequence.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");
    let lowered = svg.to_ascii_lowercase();

    for forbidden in [
        "<script",
        "foreignobject",
        "onload=",
        "onerror=",
        "javascript:",
    ] {
        assert!(
            !lowered.contains(forbidden),
            "svg should not contain forbidden pattern: {forbidden}"
        );
    }
}

#[test]
fn render_source_to_svgs_supports_newpage_with_title_override() {
    let src = "@startuml\nTitle Base\nA -> B : one\nnewpage Page Two\nB -> A : two\n@enduml\n";
    let pages = puml::render_source_to_svgs(src).expect("render should succeed");

    assert_eq!(pages.len(), 2);
    assert!(pages[0].contains(">Base<"));
    assert!(pages[1].contains(">Page Two<"));
}

#[test]
fn render_source_to_svgs_supports_family_newpage() {
    let src = "@startuml\nclass A\nnewpage Page Two\nclass B\n@enduml\n";
    let pages = puml::render_source_to_svgs(src).expect("render should succeed");

    assert_eq!(pages.len(), 2);
    assert!(pages[0].contains(">A<"));
    assert!(!pages[0].contains(">B<"));
    assert!(pages[1].contains(">Page Two<"));
    assert!(pages[1].contains(">B<"));
    assert!(!pages[1].contains(">A<"));
}

#[test]
fn render_source_to_svgs_supports_object_and_usecase_newpage() {
    for src in [
        "@startuml\nobject A\nnewpage Page Two\nobject B\n@enduml\n",
        "@startuml\n(A)\nnewpage Page Two\n(B)\n@enduml\n",
    ] {
        let pages = puml::render_source_to_svgs(src).expect("render should succeed");

        assert_eq!(pages.len(), 2);
        assert!(pages[0].contains(">A<"));
        assert!(!pages[0].contains(">B<"));
        assert!(pages[1].contains(">Page Two<"));
        assert!(pages[1].contains(">B<"));
        assert!(!pages[1].contains(">A<"));
    }
}

#[test]
fn render_svg_sequence_header_footer_and_caption_have_visible_lifecycle() {
    let src = "@startuml\nheader Trace Header\ncaption\nAudit trail\npage 1\nend caption\nfooter Rendered Footer\nA -> B : hello\n@enduml\n";
    let ast = puml::parse(src).expect("parse should succeed");
    let doc = puml::normalize(ast).expect("normalize should succeed");
    assert_eq!(doc.header.as_deref(), Some("Trace Header"));
    assert_eq!(doc.caption.as_deref(), Some("Audit trail\npage 1"));
    assert_eq!(doc.footer.as_deref(), Some("Rendered Footer"));

    let scene = layout::layout(&doc, LayoutOptions::default());
    assert!(scene.header.is_some(), "header should reach the scene");
    assert!(scene.caption.is_some(), "caption should reach the scene");
    assert!(scene.footer.is_some(), "footer should reach the scene");
    assert!(
        scene.header.as_ref().expect("header label").y < scene.participants[0].y,
        "header should reserve vertical space before participants"
    );
    assert!(
        scene.caption.as_ref().expect("caption label").y > scene.footboxes[0].y,
        "caption should render after the sequence body"
    );

    let svg = render::render_svg(&scene);
    assert!(svg.contains("class=\"sequence-header\""));
    assert!(svg.contains("class=\"sequence-caption\""));
    assert!(svg.contains("class=\"sequence-footer\""));
    assert!(svg.contains(">Trace Header<"));
    assert!(svg.contains(">Audit trail<"));
    assert!(svg.contains(">page 1<"));
    assert!(svg.contains(">Rendered Footer<"));
}

#[test]
fn render_source_to_svg_rejects_multipage_sources() {
    let src = "@startuml\nA -> B\nnewpage\nB -> A\n@enduml\n";
    let err = puml::render_source_to_svg(src).expect_err("expected multipage error");
    assert!(err.message.contains("multiple pages detected"));
}

#[test]
fn markdown_fence_frontend_hints_route_mixed_fence_rendering_deterministically() {
    let src = fixture("markdown/mixed_fences.md");
    let diagrams = extract_markdown_diagrams(&src);
    assert_eq!(diagrams.len(), 5);
    assert_eq!(diagrams[0].fence_frontend, FrontendSelection::Auto);
    assert_eq!(diagrams[1].fence_frontend, FrontendSelection::Auto);
    assert_eq!(diagrams[2].fence_frontend, FrontendSelection::Picouml);
    assert_eq!(diagrams[3].fence_frontend, FrontendSelection::Auto);
    assert_eq!(diagrams[4].fence_frontend, FrontendSelection::Mermaid);

    let mut labels = Vec::new();
    for diagram in diagrams {
        let options = ParsePipelineOptions {
            frontend: diagram.fence_frontend,
            ..ParsePipelineOptions::default()
        };
        let document = parse_with_pipeline_options(&diagram.source, &options).expect("parse");
        let model = puml::normalize(document).expect("normalize");
        let message = model
            .events
            .iter()
            .find_map(|event| match &event.kind {
                SequenceEventKind::Message { label, .. } => label.clone(),
                _ => None,
            })
            .expect("message label");
        labels.push(message);
    }

    assert_eq!(
        labels,
        vec![
            "puml-one",
            "pumlx-two",
            "picouml-three",
            "plantuml-four",
            "mermaid-five",
        ]
    );
}

#[test]
fn render_svg_handles_self_found_lost_and_modifiers() {
    let doc = SequenceDocument {
        participants: vec![
            Participant {
                id: "A".to_string(),
                display: "A".to_string(),
                role: ParticipantRole::Participant,
                explicit: true,
            },
            Participant {
                id: "B".to_string(),
                display: "B".to_string(),
                role: ParticipantRole::Participant,
                explicit: true,
            },
        ],
        events: vec![
            SequenceEvent {
                span: puml::source::Span { start: 0, end: 0 },
                kind: SequenceEventKind::Message {
                    from: "[*]".to_string(),
                    to: "A".to_string(),
                    arrow: "->".to_string(),
                    label: Some("found".to_string()),
                    style: Default::default(),
                    from_virtual: Some(puml::model::VirtualEndpoint {
                        side: puml::model::VirtualEndpointSide::Left,
                        kind: puml::model::VirtualEndpointKind::Filled,
                    }),
                    to_virtual: None,
                },
            },
            SequenceEvent {
                span: puml::source::Span { start: 0, end: 0 },
                kind: SequenceEventKind::Message {
                    from: "A".to_string(),
                    to: "A".to_string(),
                    arrow: "->".to_string(),
                    label: Some("self".to_string()),
                    style: Default::default(),
                    from_virtual: None,
                    to_virtual: None,
                },
            },
            SequenceEvent {
                span: puml::source::Span { start: 0, end: 0 },
                kind: SequenceEventKind::Message {
                    from: "A".to_string(),
                    to: "[*]".to_string(),
                    arrow: "->".to_string(),
                    label: Some("lost".to_string()),
                    style: Default::default(),
                    from_virtual: None,
                    to_virtual: Some(puml::model::VirtualEndpoint {
                        side: puml::model::VirtualEndpointSide::Right,
                        kind: puml::model::VirtualEndpointKind::Filled,
                    }),
                },
            },
            SequenceEvent {
                span: puml::source::Span { start: 0, end: 0 },
                kind: SequenceEventKind::Message {
                    from: "A".to_string(),
                    to: "B".to_string(),
                    arrow: "-->".to_string(),
                    label: Some("modifier-syntax-safe".to_string()),
                    style: Default::default(),
                    from_virtual: None,
                    to_virtual: None,
                },
            },
        ],
        ..puml::model::SequenceDocument::default()
    };
    let scene = layout::layout(&doc, LayoutOptions::default());
    let first = render::render_svg(&scene);
    let second = render::render_svg(&scene);

    assert_eq!(first, second, "render output should be deterministic");
    assert!(first.contains(">A<"));
    assert!(!first.contains(">[*]<"));
    assert_snapshot!("render_svg_handles_self_found_lost_and_modifiers", first);
}

#[test]
fn render_svg_applies_supported_sequence_skinparam_colors() {
    let src = fixture("styling/valid_skinparam_sequence_colors_supported.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(
        svg.contains("stroke=\"#ff0000\""),
        "arrow color should be applied"
    );
    assert!(
        svg.contains("stroke=\"#00aa00\""),
        "lifeline border color should be applied"
    );
    assert!(
        svg.contains("fill=\"#f0f0ff\""),
        "participant background should be applied"
    );
    assert!(
        svg.contains("stroke=\"#2222aa\""),
        "participant border should be applied"
    );
    assert!(
        svg.contains("fill=\"#ffffdd\""),
        "note background should be applied"
    );
    assert!(
        svg.contains("stroke=\"#aa8800\""),
        "note border should be applied"
    );
    assert!(
        svg.contains("fill=\"#f5f5f5\""),
        "group background should be applied"
    );
    assert!(
        svg.contains("stroke=\"#444444\""),
        "group border should be applied"
    );
    assert_snapshot!(
        "render_svg_applies_supported_sequence_skinparam_colors",
        svg
    );
}

#[test]
fn render_svg_supports_sequence_arrow_color_alias() {
    let src = "@startuml\nskinparam SequenceArrowColor #ab1010\nA -> B : hello\n@enduml\n";
    let svg = puml::render_source_to_svg(src).expect("render should succeed");
    assert!(svg.contains("stroke=\"#ab1010\""));
    assert_snapshot!("render_svg_supports_sequence_arrow_color_alias", svg);
}

#[test]
fn render_svg_skinparam_color_values_are_canonicalized_and_hardened() {
    let src = "@startuml\nskinparam ArrowColor #AaBbCc\nskinparam NoteBorderColor #112233\"/><script>\nA -> B : hi\nnote over A, B: note\n@enduml\n";
    let svg = puml::render_source_to_svg(src).expect("render should succeed");

    assert!(
        svg.contains("stroke=\"#aabbcc\""),
        "supported color should be lowercased and applied"
    );
    assert!(
        svg.contains("stroke=\"#111\""),
        "invalid note border color should keep deterministic default"
    );
    assert!(
        !svg.to_ascii_lowercase().contains("<script"),
        "unsafe skinparam token must not be emitted"
    );
}

#[test]
fn render_svg_sequence_skinparam_maxmessagesize_is_noop_and_deterministic() {
    let src = fixture("styling/valid_skinparam_maxmessagesize_supported.puml");
    let first = puml::render_source_to_svg(&src).expect("first render should succeed");
    let second = puml::render_source_to_svg(&src).expect("second render should succeed");
    assert_eq!(first, second, "render output should be deterministic");
    assert_snapshot!(
        "render_svg_sequence_skinparam_maxmessagesize_is_noop_and_deterministic",
        first
    );
}

#[test]
fn render_svg_handles_ref_else_and_multi_target_notes() {
    let src = fixture("groups/valid_ref_and_else_rendering.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    // "ref" appears in the header row; the body carries only the payload text.
    assert!(svg.contains(">ref<") || svg.contains(">ref "));
    assert!(svg.contains("else fallback"));
    assert_snapshot!("render_svg_handles_ref_else_and_multi_target_notes", svg);
}

fn fragment_notch_polygons(svg: &str) -> Vec<Vec<(i32, i32)>> {
    let doc = roxmltree::Document::parse(svg).expect("valid SVG");
    doc.descendants()
        .filter(|n| n.has_tag_name("polygon"))
        .filter_map(|n| {
            let pts: Vec<(i32, i32)> = n
                .attribute("points")?
                .split_whitespace()
                .filter_map(|pair| {
                    let (x, y) = pair.split_once(',')?;
                    Some((x.parse().ok()?, y.parse().ok()?))
                })
                .collect();
            // Pentagon fragment notch: 5 vertices with a 6px bottom-right bevel.
            (pts.len() == 5
                && pts[0].1 == pts[1].1
                && pts[1].0 == pts[2].0
                && pts[2].0 - pts[3].0 == 6
                && pts[3].1 - pts[2].1 == 6
                && pts[3].1 == pts[4].1
                && pts[4].0 == pts[0].0)
                .then_some(pts)
        })
        .collect()
}

#[test]
fn render_svg_sequence_alt_opt_loop_fixture_labels_alt_and_else() {
    let src = std::fs::read_to_string(format!(
        "{}/docs/examples/sequence/05_alt_opt_loop.puml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("sequence alt/opt/loop fixture should exist");
    let svg =
        puml::render_source_to_svg(&src).expect("sequence alt/opt/loop fixture should render");

    assert!(
        svg.contains(">alt credentials valid<"),
        "alt branch header should include the group keyword and label"
    );
    assert!(
        svg.contains(">else invalid<"),
        "else branch separator should include the group keyword and label"
    );
    let notches = fragment_notch_polygons(&svg);
    assert_eq!(
        notches.len(),
        3,
        "alt/opt/loop headers should render 3 pentagon notches"
    );
    for pair in notches.windows(2) {
        assert!(
            pair[1][0].1 > pair[0][0].1,
            "fragment notches should advance vertically"
        );
    }
}

#[test]
fn render_svg_sequence_all_group_types_fixture_uses_fragment_notches() {
    let src = std::fs::read_to_string(format!(
        "{}/docs/examples/sequence/17_all_groups.puml",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("sequence all-groups fixture should exist");
    let svg = puml::render_source_to_svg(&src).expect("sequence all-groups fixture should render");

    let expected_headers = [
        "alt success",
        "opt optional step",
        "loop retry 3 times",
        "par parallel",
        "critical critical section",
        "break on error",
        "group custom label",
    ];
    for header_text in expected_headers {
        assert!(
            svg.contains(header_text),
            "combined fragment header should keep its label text for {header_text}"
        );
    }
    let notches = fragment_notch_polygons(&svg);
    assert_eq!(
        notches.len(),
        expected_headers.len(),
        "combined fragment headers should each render a pentagon notch"
    );
    for pair in notches.windows(2) {
        assert!(
            pair[1][0].1 > pair[0][0].1,
            "all-groups pentagon notches should advance vertically"
        );
    }
}

#[test]
fn render_svg_preserves_virtual_endpoint_fidelity() {
    let src = fixture("arrows/virtual_endpoint_fidelity.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(
        svg.contains("<circle") && svg.contains("fill=\"white\""),
        "circle virtual endpoint should render"
    );
    assert!(
        svg.contains("fill=\"#111\""),
        "filled virtual endpoint should render"
    );
    assert!(
        svg.contains("x1=\"") && svg.contains("stroke=\"#111\" stroke-width=\"1.5\""),
        "line-based virtual endpoint markers should render"
    );
    assert_snapshot!("render_svg_preserves_virtual_endpoint_fidelity", svg);
}

#[test]
fn render_svg_note_across_spans_content_width() {
    let src = fixture("notes/valid_note_across_multi.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(svg.contains("cluster note"));
    assert_snapshot!("render_svg_note_across_spans_content_width", svg);
}

#[test]
fn render_svg_expands_note_ref_and_group_for_long_multiline_text() {
    let src = fixture("groups/valid_overflow_long_blocks.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(svg.contains("very long yellow note line"));
    assert!(svg.contains("External dependency handshake"));
    assert!(svg.contains("group This group label is intentionally verbose"));
    assert_snapshot!(
        "render_svg_expands_note_ref_and_group_for_long_multiline_text",
        svg
    );
}

#[test]
fn render_svg_hides_footbox_and_ends_lifelines_above_footer_area() {
    let src = "@startuml\nhide footbox\nparticipant A\nparticipant B\nA -> B : hello\n@enduml\n";
    let ast = puml::parse(src).expect("parse should succeed");
    let doc = puml::normalize(ast).expect("normalize should succeed");
    let scene = layout::layout(&doc, LayoutOptions::default());
    let svg = render::render_svg(&scene);

    assert!(scene.footboxes.is_empty(), "footboxes should be omitted");
    assert_eq!(scene.lifelines.len(), 2);
    assert!(
        scene.lifelines.iter().all(|l| l.y2 < scene.height - 24),
        "lifelines should end above reserved footer/caption area"
    );
    assert_eq!(
        svg.match_indices("fill=\"#f6f6f6\"").count(),
        2,
        "only top participant boxes should be rendered"
    );
    assert_snapshot!(
        "render_svg_hides_footbox_and_ends_lifelines_above_footer_area",
        svg
    );
}

#[test]
fn render_svg_shows_footbox_and_lifelines_reach_it() {
    let src = "@startuml\nshow footbox\nparticipant A\nparticipant B\nA -> B : hello\n@enduml\n";
    let ast = puml::parse(src).expect("parse should succeed");
    let doc = puml::normalize(ast).expect("normalize should succeed");
    let scene = layout::layout(&doc, LayoutOptions::default());
    let svg = render::render_svg(&scene);

    assert_eq!(
        scene.footboxes.len(),
        2,
        "bottom footboxes should be rendered"
    );
    assert_eq!(scene.lifelines.len(), 2);
    for (lifeline, footbox) in scene.lifelines.iter().zip(scene.footboxes.iter()) {
        assert_eq!(lifeline.participant_id, footbox.id);
        assert_eq!(lifeline.y2, footbox.y);
    }
    assert_eq!(
        svg.match_indices("fill=\"#f6f6f6\"").count(),
        4,
        "top and bottom participant boxes should be rendered"
    );
    assert_snapshot!("render_svg_shows_footbox_and_lifelines_reach_it", svg);
}

#[test]
fn render_svg_renders_separator_delay_divider_and_spacer_distinctly() {
    let src = fixture("structure/valid_separator_delay_divider_spacer.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(svg.contains("== Stage 1 =="));
    assert!(svg.contains("Midpoint"));
    assert!(svg.contains("wait"));
    assert_snapshot!(
        "render_svg_renders_separator_delay_divider_and_spacer_distinctly",
        svg
    );
}

#[test]
fn render_svg_renders_distinct_participant_kinds() {
    let src = fixture("e2e/participant_kinds.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    let assert_count = |pattern: &str, expected: usize, label: &str| {
        assert_eq!(
            svg.match_indices(pattern).count(),
            expected,
            "{label} signature count mismatch for pattern: {pattern}"
        );
    };

    // Each role appears twice (header + footbox), so signatures should appear twice.
    // Queue now renders as a horizontal cylinder with neutral blue palette (no pink/red).
    assert_count(
        "fill=\"#e9f5ff\" stroke=\"#1b5e8a\" stroke-width=\"1\"",
        8, // 6 database cylinder parts + 2 queue main rects
        "database and queue blue rects",
    );
    // Queue ellipse end-caps (2 per participant × 2 positions = 4 total)
    assert_count(
        "fill=\"#d0eaff\" stroke=\"#1b5e8a\" stroke-width=\"1\"",
        4,
        "queue ellipse caps",
    );
    let doc = roxmltree::Document::parse(&svg).expect("valid SVG");
    let attr_i32 = |node: roxmltree::Node<'_, '_>, name: &str| -> i32 {
        node.attribute(name)
            .and_then(|v| v.parse::<i32>().ok())
            .unwrap_or_else(|| panic!("missing integer attr {name}"))
    };

    // Collections stacked tabs: two 24×8 tabs at header and two at footbox (+6,+2 offset).
    let tab_rects: Vec<(i32, i32)> = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("rect")
                && n.attribute("width") == Some("24")
                && n.attribute("height") == Some("8")
        })
        .map(|n| (attr_i32(n, "x"), attr_i32(n, "y")))
        .collect();
    assert_eq!(
        tab_rects.len(),
        4,
        "collections header+footbox stacked tabs"
    );
    assert_eq!(
        (
            tab_rects[1].0 - tab_rects[0].0,
            tab_rects[1].1 - tab_rects[0].1
        ),
        (6, 2),
        "collections top stacked tab offset"
    );
    assert_count(
        "fill=\"#edf7ed\" stroke=\"#2d6a2d\" stroke-width=\"1\"",
        2,
        "control polygon",
    );
    let control_midlines = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("line")
                && n.attribute("stroke") == Some("#2d6a2d")
                && n.attribute("y1") == n.attribute("y2")
        })
        .count();
    assert_eq!(control_midlines, 2, "control top and footbox midlines");
    assert_count(
        "fill=\"#f4f0ff\" stroke=\"#4e3a8f\" stroke-width=\"1\"",
        2,
        "entity base box",
    );
    let entity_dividers = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("line")
                && n.attribute("stroke") == Some("#4e3a8f")
                && n.attribute("y1") == n.attribute("y2")
        })
        .count();
    assert_eq!(entity_dividers, 2, "entity top and footbox dividers");
    assert_count("stroke-dasharray=\"5 3\"", 2, "boundary dashed box");
    let boundary_rails = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("line")
                && n.attribute("stroke") == Some("#1b5e8a")
                && n.attribute("x1") == n.attribute("x2")
        })
        .count();
    assert_eq!(
        boundary_rails, 4,
        "boundary left/right rails (header+footbox)"
    );
    assert_count(
        "fill=\"#fff3e0\" stroke=\"#8a5a00\" stroke-width=\"1\"",
        2,
        "actor box",
    );
    // Canonical actor heads: r=6, stroke-width=1.5 (issue #715)
    let actor_heads = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("circle")
                && n.attribute("r") == Some("6")
                && n.attribute("stroke") == Some("#8a5a00")
        })
        .count();
    assert_eq!(actor_heads, 2, "actor header and footbox heads");
    // Canonical actor stick legs: cx±8 horizontal spread, 16px drop
    let actor_right_legs = doc
        .descendants()
        .filter(|n| {
            n.has_tag_name("line")
                && n.attribute("stroke") == Some("#8a5a00")
                && attr_i32(*n, "x2") - attr_i32(*n, "x1") == 8
                && attr_i32(*n, "y2") - attr_i32(*n, "y1") == 16
        })
        .count();
    assert_eq!(actor_right_legs, 2, "actor header and footbox right legs");

    assert_snapshot!("render_svg_renders_distinct_participant_kinds", svg);
}

#[test]
fn overflow_scene_text_anchors_stay_within_note_and_group_bounds() {
    let src = fixture("overflow/overflow_notes_refs_groups.puml");
    let ast = puml::parse(&src).expect("parse should succeed");
    let doc = puml::normalize(ast).expect("normalize should succeed");
    let scene = layout::layout(&doc, LayoutOptions::default());

    for note in &scene.notes {
        for (idx, _) in note.text.lines().enumerate() {
            let text_y = note.y + 20 + (idx as i32 * 16);
            assert!(
                text_y > note.y && text_y <= note.y + note.height,
                "note text baseline should stay within note rect bounds"
            );
        }
    }

    for group in &scene.groups {
        if let Some(label) = &group.label {
            let header_y = group.y + 16;
            assert!(
                header_y > group.y && header_y <= group.y + group.height,
                "group header baseline should stay within group rect bounds"
            );
            if group.kind.eq_ignore_ascii_case("ref") {
                for (idx, _) in label.lines().skip(1).enumerate() {
                    let text_y = group.y + 32 + (idx as i32 * 16);
                    assert!(
                        text_y > group.y && text_y <= group.y + group.height,
                        "ref body baseline should stay within ref rect bounds"
                    );
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
struct SvgRect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    fill: String,
}

#[derive(Debug, Clone)]
struct SvgText {
    x: i32,
    y: i32,
    text: String,
}

#[derive(Debug, Clone)]
struct SvgLine {
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    stroke: String,
    stroke_width: i32,
    dash: Option<String>,
    visibility: Option<String>,
    marker_end: Option<String>,
    from: Option<String>,
    to: Option<String>,
    direction: Option<String>,
    relation_style: Option<String>,
}

#[derive(Debug, Clone)]
struct SvgCircle {
    stroke: String,
    class: Option<String>,
}

fn parse_svg_attr(tag: &str, key: &str) -> Option<String> {
    let pat = format!("{key}=\"");
    let start = tag.find(&pat)? + pat.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn parse_svg_lines(svg: &str) -> Vec<SvgLine> {
    let mut lines = Vec::new();
    for tag in parse_svg_line_tags(svg) {
        let (Some(x1), Some(y1), Some(x2), Some(y2), Some(stroke), Some(stroke_width)) = (
            parse_svg_attr(tag, "x1").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "y1").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "x2").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "y2").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "stroke"),
            parse_svg_attr(tag, "stroke-width").and_then(|v| v.parse::<i32>().ok()),
        ) else {
            continue;
        };
        lines.push(SvgLine {
            x1,
            y1,
            x2,
            y2,
            stroke,
            stroke_width,
            dash: parse_svg_attr(tag, "stroke-dasharray"),
            visibility: parse_svg_attr(tag, "visibility"),
            marker_end: parse_svg_attr(tag, "marker-end"),
            from: parse_svg_attr(tag, "data-uml-from"),
            to: parse_svg_attr(tag, "data-uml-to"),
            direction: parse_svg_attr(tag, "data-uml-direction"),
            relation_style: parse_svg_attr(tag, "data-uml-relation-style"),
        });
    }
    lines
}

fn parse_svg_line_tags(svg: &str) -> Vec<&str> {
    parse_svg_self_closing_tags(svg, "line")
}

fn parse_svg_rect_tags(svg: &str) -> Vec<&str> {
    parse_svg_self_closing_tags(svg, "rect")
}

fn parse_svg_self_closing_tags<'a>(svg: &'a str, tag_name: &str) -> Vec<&'a str> {
    let needle = format!("<{tag_name} ");
    svg.split(&needle)
        .skip(1)
        .filter_map(|chunk| chunk.find("/>").map(|end| &chunk[..end]))
        .collect()
}

fn parse_svg_circles(svg: &str) -> Vec<SvgCircle> {
    parse_svg_self_closing_tags(svg, "circle")
        .into_iter()
        .filter_map(|tag| {
            Some(SvgCircle {
                stroke: parse_svg_attr(tag, "stroke")?,
                class: parse_svg_attr(tag, "class"),
            })
        })
        .collect()
}

fn parse_svg_rects(svg: &str) -> Vec<SvgRect> {
    let mut rects = Vec::new();
    for chunk in svg.split("<rect ").skip(1) {
        let Some(end) = chunk.find("/>") else {
            continue;
        };
        let tag = &chunk[..end];
        let (Some(x), Some(y), Some(width), Some(height), Some(fill)) = (
            parse_svg_attr(tag, "x").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "y").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "width").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "height").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(tag, "fill"),
        ) else {
            continue;
        };
        rects.push(SvgRect {
            x,
            y,
            width,
            height,
            fill,
        });
    }
    for chunk in svg.split("<path ").skip(1) {
        let Some(end) = chunk.find("/>") else {
            continue;
        };
        let tag = &chunk[..end];
        let (Some(d), Some(fill)) = (parse_svg_attr(tag, "d"), parse_svg_attr(tag, "fill")) else {
            continue;
        };
        if fill == "none" || !d.starts_with('M') {
            continue;
        }
        let parts = d.split_whitespace().collect::<Vec<_>>();
        let Some(start) = parts.first().and_then(|p| p.strip_prefix('M')) else {
            continue;
        };
        let Some((x, y)) = start.split_once(',') else {
            continue;
        };
        let (Ok(x), Ok(y)) = (x.parse::<i32>(), y.parse::<i32>()) else {
            continue;
        };
        let mut max_x = x;
        let mut max_y = y;
        for part in parts.iter().skip(1) {
            if let Some(value) = part.strip_prefix('H') {
                if let Ok(value) = value.parse::<i32>() {
                    max_x = max_x.max(value);
                }
            } else if let Some(value) = part.strip_prefix('V') {
                if let Ok(value) = value.parse::<i32>() {
                    max_y = max_y.max(value);
                }
            } else if let Some(value) = part.strip_prefix('L') {
                if let Ok(value) = value.parse::<i32>() {
                    max_x = max_x.max(value);
                }
            }
        }
        rects.push(SvgRect {
            x,
            y,
            width: max_x - x,
            height: max_y - y,
            fill,
        });
    }
    for chunk in svg.split("<polygon ").skip(1) {
        let Some(end) = chunk.find("/>") else {
            continue;
        };
        let tag = &chunk[..end];
        let (Some(points), Some(fill)) =
            (parse_svg_attr(tag, "points"), parse_svg_attr(tag, "fill"))
        else {
            continue;
        };
        let coords = points
            .split(|c: char| !c.is_ascii_digit() && c != '-')
            .filter_map(|n| n.parse::<i32>().ok())
            .collect::<Vec<_>>();
        if coords.len() < 6 {
            continue;
        }
        let xs = coords.iter().step_by(2).copied().collect::<Vec<_>>();
        let ys = coords
            .iter()
            .skip(1)
            .step_by(2)
            .copied()
            .collect::<Vec<_>>();
        let (Some(min_x), Some(max_x), Some(min_y), Some(max_y)) = (
            xs.iter().min(),
            xs.iter().max(),
            ys.iter().min(),
            ys.iter().max(),
        ) else {
            continue;
        };
        rects.push(SvgRect {
            x: *min_x,
            y: *min_y,
            width: max_x - min_x,
            height: max_y - min_y,
            fill,
        });
    }
    rects
}

fn parse_svg_texts(svg: &str) -> Vec<SvgText> {
    let mut texts = Vec::new();
    for chunk in svg.split("<text ").skip(1) {
        let Some(close) = chunk.find('>') else {
            continue;
        };
        let attrs = &chunk[..close];
        let body = &chunk[close + 1..];
        let Some(end) = body.find("</text>") else {
            continue;
        };
        let content = body[..end].to_string();
        let (Some(x), Some(y)) = (
            parse_svg_attr(attrs, "x").and_then(|v| v.parse::<i32>().ok()),
            parse_svg_attr(attrs, "y").and_then(|v| v.parse::<i32>().ok()),
        ) else {
            continue;
        };
        texts.push(SvgText {
            x,
            y,
            text: content,
        });
    }
    texts
}

fn parse_svg_viewbox_width(svg: &str) -> Option<i32> {
    let svg_tag = svg.split("<svg ").nth(1)?.split('>').next()?;
    let viewbox = parse_svg_attr(svg_tag, "viewBox")?;
    let mut parts = viewbox.split_whitespace();
    let _min_x = parts.next()?;
    let _min_y = parts.next()?;
    let width = parts.next()?.parse::<i32>().ok()?;
    Some(width)
}

#[test]
fn overflow_svg_text_positions_stay_within_associated_rects() {
    let src = fixture("overflow/overflow_notes_refs_groups.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");
    let rects = parse_svg_rects(&svg);
    let texts = parse_svg_texts(&svg);

    let note_rects = rects
        .iter()
        .filter(|r| r.fill == "#fff8c4")
        .collect::<Vec<_>>();
    let group_rects = rects
        .iter()
        .filter(|r| r.fill == "#eef6ff" || r.fill == "#fafafa")
        .collect::<Vec<_>>();
    assert!(!note_rects.is_empty(), "expected at least one note rect");
    assert!(
        !group_rects.is_empty(),
        "expected at least one group/ref rect"
    );

    let tracked = [
        "note_line_one_for_bounds_guardrail",
        "note_line_two_for_bounds_guardrail",
        "note_line_three_for_bounds_guardrail",
        "alt branch_label_for_bounds_guardrail",
        "ref_line_one_for_bounds_guardrail",
        "ref_line_two_for_bounds_guardrail",
        "ref_line_three_for_bounds_guardrail",
        "ref_line_four_for_bounds_guardrail",
    ];

    let mut seen = HashSet::new();
    for text in texts {
        if !tracked.contains(&text.text.as_str()) {
            continue;
        }
        seen.insert(text.text.clone());
        let owner = note_rects
            .iter()
            .copied()
            .chain(group_rects.iter().copied())
            .find(|r| {
                text.x >= r.x && text.x <= r.x + r.width && text.y > r.y && text.y <= r.y + r.height
            });
        assert!(
            owner.is_some(),
            "tracked text should stay inside associated note/ref/group rect bounds: {}",
            text.text
        );
    }

    for expected in tracked {
        assert!(
            seen.contains(expected),
            "expected tracked overflow guardrail text in svg: {expected}"
        );
    }
}

#[test]
fn class_stereotype_edge_labels_appear_on_vertical_chain() {
    // Regression for #1382: edge labels on vertical class chains must appear in
    // the SVG. With the collision-only label-push fix, labels in the vertical
    // gap between boxes stay centered on the edge (no x-push), which is correct
    // PlantUML parity behaviour for labels that do not y-overlap any class box.
    let src = r#"@startuml
class UserController <<controller>>
class UserService <<service>>
class UserRepository <<repository>>
class User <<entity>>
UserController --> UserService : delegates
UserService --> UserRepository : persists
UserRepository --> User : maps
@enduml
"#;
    let svg = puml::render_source_to_svg(src).expect("render should succeed");

    // All three relation labels must appear in the rendered SVG.
    for label in ["delegates", "persists", "maps"] {
        assert!(
            svg.contains(label),
            "relation label '{label}' must appear in the SVG output"
        );
    }
}

#[test]
fn render_svg_wraps_long_message_labels_without_viewbox_clipping() {
    let src = fixture("overflow/overflow_message_labels.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");

    assert!(svg.contains("LEFTE"));
    // Density retune hard-breaks long unbreakable tokens; assert a prefix that survives the wrap.
    assert!(svg.contains("CENTEROVERFL"));
    assert!(svg.contains("RIGHT"));
    assert_snapshot!(
        "render_svg_wraps_long_message_labels_without_viewbox_clipping",
        svg
    );
}

#[test]
fn overflow_message_label_positions_stay_within_scene_viewbox() {
    let src = fixture("overflow/overflow_message_labels.puml");
    let ast = puml::parse(&src).expect("parse should succeed");
    let doc = puml::normalize(ast).expect("normalize should succeed");
    let scene = layout::layout(&doc, LayoutOptions::default());

    for message in &scene.messages {
        if message.label_lines.is_empty() {
            continue;
        }
        let tx = ((message.x1 + message.x2) / 2) + 2;
        let start_y =
            message.y - 8 - (((message.label_lines.len() as i32) - 1) * MESSAGE_LABEL_LINE_GAP);
        for (idx, line) in message.label_lines.iter().enumerate() {
            let width = (line.chars().count() as i32) * 7;
            let left = tx - (width / 2);
            let right = tx + (width / 2);
            let y = start_y + (idx as i32 * MESSAGE_LABEL_LINE_GAP);

            assert!(left >= 0, "message label left edge should be in viewBox");
            assert!(
                right <= scene.width,
                "message label right edge should be in viewBox"
            );
            assert!(y >= 0, "message label baseline should be in viewBox");
            assert!(
                y <= scene.height,
                "message label baseline should be in viewBox"
            );
        }
    }
}

#[test]
fn overflow_unbroken_tokens_stay_within_note_and_ref_rects() {
    let src = fixture("overflow/overflow_unbroken_tokens.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");
    let rects = parse_svg_rects(&svg);
    let texts = parse_svg_texts(&svg);

    let note_rects = rects
        .iter()
        .filter(|r| r.fill == "#fff8c4")
        .collect::<Vec<_>>();
    let ref_rects = rects
        .iter()
        .filter(|r| r.fill == "#eef6ff")
        .collect::<Vec<_>>();

    assert!(!note_rects.is_empty(), "expected note rects");
    assert!(!ref_rects.is_empty(), "expected ref rects");

    let tracked = [
        "note_unbroken_token_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "ref_unbroken_token_BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB",
    ];

    for token in tracked {
        let text = texts
            .iter()
            .find(|t| t.text == token)
            .unwrap_or_else(|| panic!("expected token in svg: {token}"));
        let owner = note_rects
            .iter()
            .copied()
            .chain(ref_rects.iter().copied())
            .find(|r| {
                text.x >= r.x && text.x <= r.x + r.width && text.y > r.y && text.y <= r.y + r.height
            });
        assert!(
            owner.is_some(),
            "unbroken overflow token should stay inside note/ref bounds: {token}"
        );
    }

    assert_snapshot!(
        "overflow_unbroken_tokens_stay_within_note_and_ref_rects",
        svg
    );
}

#[test]
fn overflow_advanced_note_ref_forms_do_not_overlap_and_render_deterministically() {
    let src = fixture("overflow/overflow_note_ref_advanced_forms_nonoverlap.puml");
    let ast = puml::parse(&src).expect("parse should succeed");
    let doc = puml::normalize(ast).expect("normalize should succeed");
    let scene = layout::layout(&doc, LayoutOptions::default());

    let mut blocks = Vec::new();
    for note in &scene.notes {
        blocks.push(("note", note.y, note.y + note.height));
    }
    for group in &scene.groups {
        if group.kind.eq_ignore_ascii_case("ref") {
            blocks.push(("ref", group.y, group.y + group.height));
        }
    }

    blocks.sort_by_key(|(_, y, _)| *y);
    for window in blocks.windows(2) {
        let (first_kind, _first_y, first_bottom) = window[0];
        let (second_kind, second_y, _second_bottom) = window[1];
        assert!(
            second_y >= first_bottom,
            "advanced annotation boxes should not overlap: {first_kind} bottom {} > {second_kind} top {}",
            first_bottom,
            second_y
        );
    }

    let svg = render::render_svg(&scene);
    let rerendered = puml::render_source_to_svg(&src).expect("render should succeed");
    assert_eq!(svg, rerendered, "render output should be deterministic");
    assert_snapshot!(
        "overflow_advanced_note_ref_forms_do_not_overlap_and_render_deterministically",
        svg
    );
}

#[test]
fn overflow_multiline_group_ref_note_combo_stays_within_rects() {
    let src = fixture("overflow/overflow_multiline_group_ref_note_combo.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");
    let rects = parse_svg_rects(&svg);
    let texts = parse_svg_texts(&svg);

    let note_rects = rects
        .iter()
        .filter(|r| r.fill == "#fff8c4")
        .collect::<Vec<_>>();
    let group_rects = rects
        .iter()
        .filter(|r| r.fill == "#eef6ff" || r.fill == "#fafafa")
        .collect::<Vec<_>>();
    let viewbox_width = parse_svg_viewbox_width(&svg).expect("svg should include viewBox width");

    assert!(!note_rects.is_empty(), "expected note rects");
    assert!(!group_rects.is_empty(), "expected group/ref rects");

    let tracked = [
        "combo_note_line_1_with_a_very_long_unbroken_token_CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC",
        "combo_ref_line_1_with_a_very_long_unbroken_token_DDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDDD",
        "fallback_note_line_1_with_long_unbroken_token_EEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEEE",
    ];

    for line in tracked {
        let text = texts
            .iter()
            .find(|t| t.text == line)
            .unwrap_or_else(|| panic!("expected combo overflow text in svg: {line}"));
        let owner = note_rects
            .iter()
            .copied()
            .chain(group_rects.iter().copied())
            .find(|r| {
                text.x >= r.x && text.x <= r.x + r.width && text.y > r.y && text.y <= r.y + r.height
            });
        assert!(
            owner.is_some(),
            "combo overflow text should stay within associated rects: {line}"
        );
        if let Some(note_rect) = note_rects
            .iter()
            .copied()
            .find(|r| text.x >= r.x && text.y > r.y && text.y <= r.y + r.height)
        {
            let conservative_right = text.x + ((text.text.chars().count() as i32) * 7);
            assert!(
                conservative_right <= note_rect.x + note_rect.width,
                "long note text should fit note rect width without right-edge clipping: {line}"
            );
            assert!(
                conservative_right <= viewbox_width,
                "long note text should fit scene viewBox width without right-edge clipping: {line}"
            );
        }
    }

    assert_snapshot!(
        "overflow_multiline_group_ref_note_combo_stays_within_rects",
        svg
    );
}

#[test]
fn overflow_dense_participant_headers_keep_text_inside_header_boxes() {
    let src = fixture("overflow/overflow_dense_participant_headers.puml");
    let svg = puml::render_source_to_svg(&src).expect("render should succeed");
    let rects = parse_svg_rects(&svg);
    let texts = parse_svg_texts(&svg);

    let participant_rects = rects
        .iter()
        .filter(|r| r.fill == "#f6f6f6")
        .collect::<Vec<_>>();
    assert!(
        participant_rects.len() >= 6,
        "expected participant header and footbox rects"
    );

    let tracked_prefixes = [
        "ParticipantHeaderAlpha",
        "ParticipantHeaderBeta",
        "ParticipantHeaderGamma",
        "ParticipantHeaderDelta",
        "ParticipantHeaderEpsilon",
        "ParticipantHeaderZeta",
    ];

    for text in texts {
        if !tracked_prefixes.iter().any(|p| text.text.starts_with(p)) {
            continue;
        }
        let owner = participant_rects.iter().copied().find(|r| {
            text.x >= r.x && text.x <= r.x + r.width && text.y > r.y && text.y <= r.y + r.height
        });
        assert!(
            owner.is_some(),
            "dense participant header text should stay inside participant box: {}",
            text.text
        );
    }

    assert_snapshot!(
        "overflow_dense_participant_headers_keep_text_inside_header_boxes",
        svg
    );
}

#[test]
fn lifelines_start_below_wrapped_participant_headers() {
    let src = "@startuml\nparticipant \"Participant Header With Many Wrapped Words For Height Growth\" as P\nP -> P: ping\n@enduml\n";
    let doc = puml::parse(src).expect("parse");
    let model = puml::normalize(doc).expect("normalize");
    let scene = layout::layout(&model, LayoutOptions::default());

    let participant = scene
        .participants
        .iter()
        .find(|p| p.id == "P")
        .expect("participant");
    let lifeline = scene
        .lifelines
        .iter()
        .find(|l| l.participant_id == "P")
        .expect("lifeline");

    assert_eq!(
        lifeline.y1,
        participant.y + participant.height,
        "lifeline should start at participant box bottom"
    );
}

/// Regression test for #731: a self-loop inside a break/group block must not
/// overlap the label of the immediately following message.  The self-loop
/// U-shape extends SELF_LOOP_DROP (32 px) below its `y`; the next message's
/// label is placed 8 px above its own `y`.  Adequate row allocation for the
/// self-loop must ensure the following message label is strictly below the
/// loop bottom.
#[test]
fn regression_731_self_loop_in_break_block_clears_following_message_label() {
    let src = "@startuml\nAlice -> Bob: request\nbreak on error\n  Alice -> Alice: abort\n  Alice -> Bob: cleanup\nend\nBob -> Alice: response\n@enduml\n";
    let doc = puml::parse(src).expect("parse");
    let model = puml::normalize(doc).expect("normalize");
    let scene = layout::layout(&model, LayoutOptions::default());

    let self_loop = scene
        .messages
        .iter()
        .find(|m| m.from_id == m.to_id && m.label.as_deref() == Some("abort"))
        .expect("abort self-loop must be in the scene");

    let cleanup = scene
        .messages
        .iter()
        .find(|m| m.label.as_deref() == Some("cleanup"))
        .expect("cleanup message must follow the self-loop");

    // SELF_LOOP_DROP = 32 px (must match constant in layout.rs / render/sequence.rs)
    let self_loop_bottom = self_loop.route_y + 32;
    // label of next message sits 8 px above its line
    let cleanup_label_top = cleanup.route_y - 8;

    assert!(
        cleanup_label_top > self_loop_bottom,
        "cleanup label top (y={cleanup_label_top}) must be strictly below self-loop bottom \
        (y={self_loop_bottom}); self-loop overlapping following message label (issue #731)"
    );
}
