use puml::{
    compile_with_options, dispatch_with_options, FrontendSelection, ParsePipelineOptions,
    WorkerRequest, WorkerResponsePayload,
};

#[test]
fn explicit_frontends_reach_the_model_and_worker_preview() {
    for (frontend, source) in [
        (
            FrontendSelection::Mermaid,
            "sequenceDiagram\r\n%% comment\r\n\r\nAlice->Bob: request\r\n",
        ),
        (
            FrontendSelection::Picouml,
            "@startpicouml\nAlice => Bob : request\n@endpicouml\n",
        ),
    ] {
        let options = ParsePipelineOptions {
            frontend,
            ..Default::default()
        };
        let result = compile_with_options(source, &options).unwrap();
        assert!(result.ok, "{:?}", result.diagnostics);
        assert_eq!(result.family, "sequence", "{frontend:?}");
        assert_eq!(result.model_summary.node_count, 2);
        assert_eq!(result.model_summary.edge_count, 1);
        assert_eq!(result.svg_pages.len(), 1);
        assert!(result.svg_pages[0].contains("request"));
        let message = result.symbols.iter().find(|s| s.kind == "message").unwrap();
        assert_eq!(
            source[message.span.start..message.span.end].trim(),
            source
                .lines()
                .find(|line| line.contains("request"))
                .unwrap()
        );
        let response =
            dispatch_with_options(WorkerRequest::compile("preview", source), &options).unwrap();
        let WorkerResponsePayload::Compile(preview) = response.payload.unwrap() else {
            panic!("expected compile response")
        };
        assert_eq!(preview, result);
    }
}

#[test]
fn include_root_and_injected_names_apply_to_symbols_and_svg() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("actors.puml"), "participant $SERVICE\n").unwrap();
    let source = "@startuml\n!include actors.puml\nAlice -> $SERVICE: hello\n@enduml\n";
    let options = ParsePipelineOptions {
        include_root: Some(dir.path().into()),
        inject_vars: [("SERVICE".to_owned(), "Ledger".to_owned())].into(),
        ..Default::default()
    };
    let result = compile_with_options(source, &options).unwrap();
    assert!(result.ok, "{:?}", result.diagnostics);
    assert_eq!(result.model_summary.node_count, 2);
    assert!(result
        .symbols
        .iter()
        .any(|s| s.kind == "participant" && s.name == "Ledger"));
    assert!(result.svg_pages[0].contains("Ledger"));
    let denied = puml::compile(source).unwrap();
    assert!(!denied.ok);
    assert!(denied.svg_pages.is_empty());
    assert_eq!(
        denied.diagnostics[0].code.as_deref(),
        Some("E_INCLUDE_ROOT_REQUIRED")
    );
}

#[test]
fn mermaid_warnings_and_parse_errors_use_original_source_locations() {
    let options = ParsePipelineOptions {
        frontend: FrontendSelection::Mermaid,
        ..Default::default()
    };
    let source = "flowchart TD\nclassDef hot fill:#fef3c7,stroke:#92400e\nA[API]:::hot\n";
    let result = compile_with_options(source, &options).unwrap();
    assert!(result.ok);
    assert_eq!(result.svg_pages.len(), 1);
    let warning = &result.diagnostics[0];
    assert_eq!(warning.code.as_deref(), Some("W_MERMAID_STYLE_PARTIAL"));
    assert_eq!(warning.severity, "warning");
    assert_eq!((warning.line, warning.column), (Some(2), Some(1)));
    let span = warning.span.unwrap();
    assert_eq!(
        &source[span.start..span.end],
        source.lines().nth(1).unwrap()
    );
    let invalid = compile_with_options("sequenceDiagram\nparticipant\n", &options).unwrap();
    assert!(!invalid.ok);
    assert!(invalid.svg_pages.is_empty());
    assert_eq!(invalid.diagnostics[0].severity, "error");
    assert_eq!(invalid.diagnostics[0].line, Some(2));
    assert_eq!(
        invalid.diagnostics[0].code.as_deref(),
        Some("E_MERMAID_CONSTRUCT_UNSUPPORTED")
    );
}
