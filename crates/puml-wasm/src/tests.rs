use super::*;
use serde_json::Value;

fn ok_pages(json: &str) -> Vec<String> {
    let parsed: Value = serde_json::from_str(json).expect("json");
    parsed["ok"]
        .as_array()
        .expect("ok pages")
        .iter()
        .map(|v| v.as_str().expect("svg").to_string())
        .collect()
}

fn repo_fixture(rel: &str) -> String {
    let path = format!("{}/../../tests/fixtures/{rel}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {path}: {e}"))
}

fn svg_text(svg: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in svg.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn render_json_with_frontend_routes_picouml_sequence() {
    let pages = ok_pages(&render_svgs_json_with_frontend(
        "@startpicouml\nAlice => Bob : request\n@endpicouml\n",
        "picouml",
    ));
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("<svg"));
    assert!(pages[0].contains("request"));
}

#[test]
fn compile_json_reports_pages_family_diagnostics_and_tokens() {
    let parsed: Value =
        serde_json::from_str(&compile_json("@startuml\nclass User\n@enduml\n")).expect("json");

    assert_eq!(parsed["schema"], "puml.compile");
    assert_eq!(parsed["schemaVersion"], 1);
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["family"], "class");
    assert_eq!(parsed["pageCount"], 1);
    assert!(parsed["pages"][0]["svg"]
        .as_str()
        .expect("svg")
        .contains("User"));
    assert_eq!(parsed["pages"][0]["mediaType"], "image/svg+xml");
    assert_eq!(parsed["pages"][0]["artifact"]["format"], "svg");
    assert!(
        parsed["pages"][0]["artifact"]["dimensions"]["width"]
            .as_f64()
            .expect("artifact width")
            > 0.0
    );
    assert_eq!(parsed["model"]["kind"], "Class");
    assert_eq!(parsed["scene"]["kind"], "RenderScene");
    assert_eq!(parsed["scene"]["typed"], true);
    assert!(parsed["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .is_empty());
    assert!(parsed["semanticTokens"]
        .as_array()
        .expect("semantic tokens")
        .iter()
        .any(|token| token["kind"] == "keyword"));
    assert_eq!(parsed["languageService"]["schema"], "puml.languageService");
    assert!(parsed["languageService"]["completion"]["items"]
        .as_array()
        .expect("completion items")
        .iter()
        .any(|item| item["label"] == "component"));
}

#[test]
fn language_service_json_reports_shared_editor_surface() {
    let parsed: Value = serde_json::from_str(&language_service_json()).expect("json");

    assert_eq!(parsed["schema"], "puml.languageService");
    assert!(parsed["families"]
        .as_array()
        .expect("families")
        .iter()
        .any(|family| family["name"] == "sequence"));
    assert!(parsed["completion"]["items"]
        .as_array()
        .expect("completion items")
        .iter()
        .any(|item| item["label"] == "ArrowColor"
            && item["documentation"]
                .as_str()
                .expect("documentation")
                .contains("Value type: color")));
}

#[test]
fn compile_json_with_frontend_preserves_mermaid_warning_contract() {
    let parsed: Value = serde_json::from_str(&compile_json_with_frontend(
        "flowchart LR\nclassDef hot fill:#fef3c7,stroke:#92400e\nA[API]:::hot --> B\n",
        "mermaid",
    ))
    .expect("json");

    assert_eq!(parsed["schema"], "puml.compile");
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["family"], "component");
    assert_eq!(parsed["diagnostics"][0]["code"], "W_MERMAID_STYLE_PARTIAL");
}

#[test]
fn render_json_with_frontend_routes_mermaid_class() {
    let pages = ok_pages(&render_svgs_json_with_frontend(
        "classDiagram\nclass User\nUser : +id\n",
        "mermaid",
    ));
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("<svg"));
    assert!(pages[0].contains("User"));
}

#[test]
fn render_json_with_frontend_supports_c4_alias() {
    let pages = ok_pages(&render_svgs_json_with_frontend(
        "@startuml\nPerson(u, \"User\")\nSystem(s, \"System\")\nRel(u, s, \"uses\")\n@enduml\n",
        "c4",
    ));
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("<svg"));
    assert!(pages[0].contains("User") && pages[0].contains("System"));
}

#[test]
fn render_json_with_frontend_rejects_unknown_hint() {
    let parsed: Value = serde_json::from_str(&render_svgs_json_with_frontend(
        "@startuml\nA -> B\n@enduml\n",
        "bogus",
    ))
    .expect("json");
    assert_eq!(parsed["error"]["code"], "E_FRONTEND_UNKNOWN");
}

#[test]
fn internal_render_frontend_returns_all_pages_without_js_values() {
    let source = "@startuml\nAlice -> Bob: one\nnewpage two\nBob -> Alice: two\n@enduml\n";

    let pages =
        render_svgs_for_frontend(source, FrontendSelection::Auto).expect("multi-page render");
    assert_eq!(pages.len(), 2);
    assert!(pages[0].contains("one"));
    assert!(pages[1].contains("two"));
}

#[test]
fn detect_family_covers_frontend_hints_and_errors() {
    assert_eq!(
        detect_family_for_frontend("@startuml\nstate Idle\n@enduml\n", FrontendSelection::Auto)
            .expect("detect state family"),
        puml::DiagramFamily::State
    );
    assert_eq!(
        detect_family_for_frontend("classDiagram\nclass User\n", FrontendSelection::Mermaid)
            .expect("detect mermaid class"),
        puml::DiagramFamily::Class
    );

    let err = frontend_selection_from_hint("unknown").expect_err("unknown frontend hint");
    assert!(err
        .message
        .contains("unknown frontend/dialect hint `unknown`"));
}

#[test]
fn render_json_auto_routes_specialized_families_and_reports_parse_errors() {
    let specialized = ok_pages(&render_svgs_json("@startregex\n[A-Z]+\\d?\n@endregex\n"));
    assert_eq!(specialized.len(), 1);
    assert!(specialized[0].contains("<svg"));
    assert!(specialized[0].contains("[A-Z]"));

    let parsed: Value =
        serde_json::from_str(&render_svgs_json("@startuml\nAlice ->\n@enduml\n")).expect("json");
    assert_eq!(parsed["error"]["code"], "E_ARROW_INVALID");
    assert!(parsed["error"]["message"].as_str().expect("message").len() > 8);
}

#[test]
fn multi_three_fixture_splits_into_three_distinct_pages_in_render_and_compile() {
    let src = repo_fixture("structure/multi_three.puml");
    let pages = ok_pages(&render_svgs_json(&src));
    assert_eq!(pages.len(), 3, "multi_three.puml must produce 3 SVG pages");

    assert!(pages[0].contains(">A<") && pages[0].contains(">B<") && pages[0].contains("one"));
    assert!(!pages[0].contains(">C<") && !pages[0].contains("two") && !pages[0].contains("three"));

    assert!(pages[1].contains(">B<") && pages[1].contains(">C<") && pages[1].contains("two"));
    assert!(!pages[1].contains(">A<") && !pages[1].contains("one") && !pages[1].contains("three"));

    assert!(pages[2].contains(">C<") && pages[2].contains(">A<") && pages[2].contains("three"));
    assert!(!pages[2].contains(">B<") && !pages[2].contains("one") && !pages[2].contains("two"));

    let expected = [
        puml::render_source_to_svg("@startuml\nA -> B: one\n@enduml").expect("block 1"),
        puml::render_source_to_svg("@startuml\nB -> C: two\n@enduml").expect("block 2"),
        puml::render_source_to_svg("@startuml\nC -> A: three\n@enduml").expect("block 3"),
    ];
    assert_eq!(pages, expected);

    let compiled: Value = serde_json::from_str(&compile_json(&src)).expect("compile json");
    assert_eq!(compiled["ok"], true);
    assert_eq!(compiled["family"], "sequence");
    assert_eq!(compiled["pageCount"], 3);
    let compiled_svgs: Vec<String> = compiled["pages"]
        .as_array()
        .expect("pages array")
        .iter()
        .enumerate()
        .map(|(i, p)| {
            assert_eq!(p["index"], i);
            p["svg"].as_str().expect("svg").to_string()
        })
        .collect();
    assert_eq!(compiled_svgs, expected);
}

#[test]
fn two_block_sequence_splits_cleanly_without_merging_participants() {
    let src =
        "@startuml\nAlice -> Bob: first\n@enduml\n\n@startuml\nCarol -> Dave: second\n@enduml\n";
    let pages = ok_pages(&render_svgs_json(src));
    assert_eq!(pages.len(), 2);

    assert!(pages[0].contains("Alice") && pages[0].contains("Bob") && pages[0].contains("first"));
    assert!(!pages[0].contains("Carol") && !pages[0].contains("Dave"));

    assert!(pages[1].contains("Carol") && pages[1].contains("Dave") && pages[1].contains("second"));
    assert!(!pages[1].contains("Alice") && !pages[1].contains("Bob"));

    assert_eq!(
        pages[0],
        puml::render_source_to_svg("@startuml\nAlice -> Bob: first\n@enduml").expect("block 1")
    );
    assert_eq!(
        pages[1],
        puml::render_source_to_svg("@startuml\nCarol -> Dave: second\n@enduml").expect("block 2")
    );
}

#[test]
fn newpage_and_mixed_multiblock_newpage_preserve_page_order() {
    let newpage_src =
        "@startuml\nAlice -> Bob: page one\nnewpage Page Two\nCarol -> Dave: page two\n@enduml\n";
    let pages = ok_pages(&render_svgs_json(newpage_src));
    assert_eq!(pages.len(), 2);
    assert_eq!(
        pages,
        puml::render_source_to_svgs(newpage_src).expect("library newpage")
    );

    let combined_src =
        "@startuml\nAlice -> Bob: p1\nnewpage Two\nBob -> Alice: p2\n@enduml\n@startuml\nclass Order\n@enduml\n";
    let combined_pages = ok_pages(&render_svgs_json(combined_src));
    assert_eq!(combined_pages.len(), 3);
    assert!(combined_pages[0].contains("p1"));
    assert!(combined_pages[1].contains("p2"));
    assert!(combined_pages[2].contains("Order"));

    let compiled: Value = serde_json::from_str(&compile_json(combined_src)).expect("compile json");
    assert_eq!(compiled["ok"], true);
    assert_eq!(compiled["pageCount"], 3);
}

#[test]
fn multi_block_named_comments_and_specialized_blocks_split_cleanly() {
    let named_src = repo_fixture("conformance/valid_named_blocks_and_comments.puml");
    let named_pages = ok_pages(&render_svgs_json(&named_src));
    assert_eq!(named_pages.len(), 2);
    let page0_text = svg_text(&named_pages[0]);
    assert!(
        page0_text.contains("don&#39;t split") || page0_text.contains("don't split"),
        "unexpected page 0 text: {page0_text}"
    );
    assert!(svg_text(&named_pages[1]).contains("two"));

    let specialized_multi =
        "@startregex\n[A-Z]+\n@endregex\n\n@startuml\nAlice -> Bob: after regex\n@enduml\n";
    let spec_pages = ok_pages(&render_svgs_json(specialized_multi));
    assert_eq!(spec_pages.len(), 2);
    assert!(svg_text(&spec_pages[0]).contains("[A-Z]"));
    assert!(svg_text(&spec_pages[1]).contains("after regex"));
}

#[test]
fn canonical_startpicouml_auto_detects_sequence_without_timing_fallback() {
    let src = "@startpicouml\nAlice -> Bob: Hello PicoUML\nBob --> Alice: Hi Pico\n@endpicouml\n";

    let pages = ok_pages(&render_svgs_json(src));
    assert_eq!(pages.len(), 1);
    assert!(pages[0].contains("<svg"));
    let text = svg_text(&pages[0]);
    assert!(text.contains("Alice"), "missing Alice in: {text}");
    assert!(text.contains("Bob"), "missing Bob in: {text}");
    assert!(
        text.contains("Hello PicoUML"),
        "missing Hello PicoUML in: {text}"
    );
    assert!(text.contains("Hi Pico"), "missing Hi Pico in: {text}");
    assert!(!text.contains("@0"), "must not fall back to timing @0");
    assert!(!text.contains("@10"), "must not fall back to timing @10");

    let auto_hint_pages = ok_pages(&render_svgs_json_with_frontend(src, "auto"));
    assert_eq!(auto_hint_pages, pages);

    assert_eq!(
        detect_family_for_frontend(src, FrontendSelection::Auto).expect("detect picouml family"),
        puml::DiagramFamily::Sequence
    );

    let compiled: Value = serde_json::from_str(&compile_json(src)).expect("compile picouml");
    assert_eq!(compiled["ok"], true);
    assert_eq!(compiled["family"], "sequence");
    assert_eq!(compiled["pageCount"], 1);
    assert_eq!(compiled["pages"][0]["svg"], pages[0]);

    let full_src = repo_fixture("picouml/valid_full_constructs.puml");
    let full_pages = ok_pages(&render_svgs_json(&full_src));
    assert_eq!(full_pages.len(), 1);
    let full_text = svg_text(&full_pages[0]);
    assert!(full_text.contains("Alice"), "missing Alice in: {full_text}");
    assert!(
        full_text.contains("sync call"),
        "missing sync call in: {full_text}"
    );
    assert!(!full_text.contains("@0"));
}

#[test]
fn invalid_multiblock_and_invalid_picouml_report_accurate_diagnostics_without_panicking() {
    // Unclosed second block
    let unclosed = "@startuml\nAlice -> Bob: ok\n@enduml\n@startuml\nCarol -> Dave\n";
    let unclosed_render: Value = serde_json::from_str(&render_svgs_json(unclosed)).expect("json");
    assert!(unclosed_render["error"]["message"]
        .as_str()
        .expect("error message")
        .contains("missing a closing @enduml"));
    assert_eq!(unclosed_render["error"]["line"], 4);

    let unclosed_compile: Value = serde_json::from_str(&compile_json(unclosed)).expect("json");
    assert_eq!(unclosed_compile["ok"], false);
    assert_eq!(unclosed_compile["pageCount"], 0);
    assert_eq!(
        unclosed_compile["diagnostics"][0]["range"]["start"]["line"],
        4
    );

    // Syntax error in second block keeps original line number (line 5)
    let bad_second = "@startuml\nAlice -> Bob: ok\n@enduml\n@startuml\nCarol ->\n@enduml\n";
    let bad_render: Value = serde_json::from_str(&render_svgs_json(bad_second)).expect("json");
    assert_eq!(bad_render["error"]["code"], "E_ARROW_INVALID");
    assert_eq!(bad_render["error"]["line"], 5);

    let bad_compile: Value = serde_json::from_str(&compile_json(bad_second)).expect("json");
    assert_eq!(bad_compile["ok"], false);
    assert_eq!(bad_compile["pageCount"], 0);
    assert_eq!(bad_compile["diagnostics"][0]["code"], "E_ARROW_INVALID");
    assert_eq!(bad_compile["diagnostics"][0]["range"]["start"]["line"], 5);

    // Stray @enduml before @startuml
    let stray = repo_fixture("errors/invalid_unmatched_enduml.puml");
    let stray_render: Value = serde_json::from_str(&render_svgs_json(&stray)).expect("json");
    assert!(stray_render["error"]["message"]
        .as_str()
        .expect("message")
        .contains("without a preceding @startuml"));

    // Mixed @startpicouml/@enduml under Auto
    let mixed = repo_fixture("picouml/invalid_mixed_markers.picouml");
    let mixed_render: Value = serde_json::from_str(&render_svgs_json(&mixed)).expect("json");
    assert_eq!(mixed_render["error"]["code"], "E_PICOUML_MARKER_MIXED");

    let mixed_compile: Value = serde_json::from_str(&compile_json(&mixed)).expect("json");
    assert_eq!(mixed_compile["ok"], false);
    assert_eq!(
        mixed_compile["diagnostics"][0]["code"],
        "E_PICOUML_MARKER_MIXED"
    );

    // Unterminated PicoUML block comment under Auto
    let unterminated_pico = "@startpicouml\n[/* oops\nAlice -> Bob\n@endpicouml\n";
    let unterminated_render: Value =
        serde_json::from_str(&render_svgs_json(unterminated_pico)).expect("json");
    assert_eq!(
        unterminated_render["error"]["code"],
        "E_PICOUML_BLOCK_COMMENT_UNTERMINATED"
    );
}
