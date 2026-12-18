//! Exercise the model delivered to preview clients, including the less common
//! diagram families that have their own normalizers.
use puml::compile;

#[test]
fn pages_keep_the_first_title_and_count_all_relations() {
    let result = compile("@startuml\ntitle Inventory\nclass A\nclass B\nA --> B\nnewpage Shipping\nclass C\nclass D\nC --> D\n@enduml").unwrap();
    assert!(result.ok);
    assert_eq!(result.family, "class");
    assert_eq!(result.model_summary.kind, "class");
    assert_eq!(result.model_summary.title.as_deref(), Some("Inventory"));
    assert_eq!(result.model_summary.node_count, 4);
    assert_eq!(result.model_summary.edge_count, 2);
    assert_eq!(result.svg_pages.len(), 2);
    assert!(result.svg_pages[0].contains(">A<"));
    assert!(result.svg_pages[1].contains(">D<"));
}

#[test]
fn graph_summaries_preserve_family_specific_counts() {
    for (path, family, kind, nodes, edges) in [
        // Includes both start and end pseudostates.
        ("state/01_basic", "state", "state", 4, 3),
        ("gantt/01_basic", "gantt", "timeline", 3, 1),
        ("board/01_sprint_board", "board", "board", 3, 0),
        ("files/01_repo_tree", "files", "files", 4, 0),
        ("wire/01_basic_components", "wire", "wire", 2, 2),
        ("chen/01_basic", "chen", "chen", 3, 2),
    ] {
        let source = std::fs::read_to_string(format!("docs/examples/{path}.puml")).unwrap();
        let result = compile(&source).unwrap();
        assert!(result.ok, "{path}: {:?}", result.diagnostics);
        assert_eq!(result.family, family);
        let summary = result.model_summary;
        assert_eq!(summary.kind, kind);
        assert_eq!(
            (summary.node_count, summary.edge_count),
            (nodes, edges),
            "{path}"
        );
        assert_eq!(
            summary.title.as_deref(),
            source.lines().find_map(|s| s.strip_prefix("title "))
        );
    }
}

#[test]
fn specialized_diagrams_have_a_renderable_page_and_stable_family_name() {
    for path in [
        "json/01_object",
        "yaml/01_mapping",
        "nwdiag/01_single_net",
        "archimate/01_layered",
        "regex/01_character_classes",
        "ebnf/01_simple_grammar",
        "math/01_simple",
        "sdl/01_basic_process",
        "ditaa/01_simple_ascii",
        "chart/01_bar",
        "stdlib/01_inventory",
    ] {
        let source = std::fs::read_to_string(format!("docs/examples/{path}.puml")).unwrap();
        let result = compile(&source).unwrap();
        let family = path.split_once('/').unwrap().0;
        assert!(result.ok, "{path}: {:?}", result.diagnostics);
        assert_eq!(result.family, family);
        assert_eq!(result.model_summary.kind, family);
        assert_eq!(result.svg_pages.len(), 1);
        assert!(result.svg_pages[0].contains("<svg"));
        assert_eq!(result.model_summary.edge_count, 0);
        if family == "stdlib" {
            assert!(result.model_summary.node_count > 0);
        } else {
            assert_eq!(result.model_summary.node_count, 0);
        }
    }
}
