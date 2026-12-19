use super::*;
use serde_json::Value;

fn compiled(source: &str) -> Value {
    serde_json::from_str(&compile_json(source)).expect("compile json")
}

fn compiled_with(source: &str, frontend: &str) -> Value {
    serde_json::from_str(&compile_json_with_frontend(source, frontend)).expect("compile json")
}

#[test]
fn specialized_families_agree_across_detect_render_and_compile() {
    let cases = [
        ("@startregex\n[A-Z]+\\d?\n@endregex\n", "regex", "Regex"),
        (
            "@startebnf\nexpr = \"a\" | \"b\" ;\n@endebnf\n",
            "ebnf",
            "Ebnf",
        ),
        ("@startmath\nE = mc^2\n@endmath\n", "math", "Math"),
        (
            "@startlatex Energy\n\\frac{a}{b} = c^2\n@endlatex\n",
            "math",
            "Math",
        ),
        (
            "@startditaa\n+---+\n| A |\n+---+\n@endditaa\n",
            "ditaa",
            "Ditaa",
        ),
        (
            "@STARTLATEX Energy\r\n\\frac{a}{b}\r\n@ENDLATEX\r\n",
            "math",
            "Math",
        ),
    ];
    for (source, family, kind) in cases {
        let detected =
            detect_family_for_frontend(source, FrontendSelection::Auto).expect("detect family");
        assert_eq!(detected.as_str(), family, "{source}");

        let rendered =
            render_svgs_for_frontend(source, FrontendSelection::Auto).expect("render svgs");
        let json = compiled(source);
        assert_eq!(json["ok"], true, "{source}: {json}");
        assert_eq!(json["family"], family, "{source}");
        assert_eq!(json["model"]["kind"], kind, "{source}");
        assert_eq!(json["pageCount"], 1, "{source}");
        assert_eq!(json["pages"][0]["svg"], rendered[0].as_str(), "{source}");
        assert_eq!(json["pages"][0]["artifact"]["format"], "svg");
    }
}

#[test]
fn specialized_blocks_are_preprocessed_like_the_cli() {
    let source = "@startlatex\n!define EXPR E = mc^2\nEXPR\n@endlatex\n";
    let rendered = render_svgs_for_frontend(source, FrontendSelection::Auto).expect("render");
    assert_eq!(
        rendered,
        puml::render_source_to_svgs(source).expect("library render")
    );
    assert_eq!(compiled(source)["pages"][0]["svg"], rendered[0].as_str());
}

#[test]
fn specialized_errors_keep_original_source_positions() {
    let source = "@startuml\nA -> B\n@enduml\n@startlatex\n@endlatex\n";
    let json = compiled(source);
    assert_eq!(json["ok"], false);
    assert_eq!(json["diagnostics"][0]["code"], "E_MATH_EMPTY");
    assert_eq!(json["diagnostics"][0]["line"], 4);
    assert_eq!(json["diagnostics"][0]["column"], 1);
    assert_eq!(json["diagnostics"][0]["range"]["start"]["line"], 4);
    assert!(json["diagnostics"][0]["message"]
        .as_str()
        .expect("message")
        .contains("@startlatex body is empty"));

    let mismatch = compiled("@startregex\n[A-Z]+\n@endebnf\n");
    assert_eq!(mismatch["diagnostics"][0]["code"], "E_BLOCK_MISMATCH");
    assert_eq!(mismatch["diagnostics"][0]["line"], 3);
}

#[test]
fn specialized_frontend_hints_follow_the_cli() {
    let source = "@startregex\n[A-Z]+\n@endregex\n";
    assert_eq!(compiled_with(source, "plantuml")["ok"], true);
    assert_eq!(compiled_with(source, "picouml")["family"], "regex");

    let mermaid = compiled_with(source, "mermaid");
    assert_eq!(mermaid["ok"], false);
    assert_eq!(
        mermaid["diagnostics"][0]["code"],
        "E_MERMAID_FAMILY_UNSUPPORTED"
    );
    let err = render_svgs_for_frontend(source, FrontendSelection::Mermaid).expect_err("mermaid");
    assert!(err.message.contains("E_MERMAID_FAMILY_UNSUPPORTED"));
}

#[test]
fn compile_family_names_the_diagram_family_for_timelines_and_newpages() {
    let gantt = compiled("@startgantt\n[Task] lasts 3 days\n@endgantt\n");
    assert_eq!(gantt["family"], "gantt", "{gantt}");

    let chronology = compiled("@startchronology\n2024-01-01 : Event\n@endchronology\n");
    assert_eq!(chronology["family"], "chronology", "{chronology}");

    let pages = compiled("@startuml\nclass A\nbad_one\nnewpage\nclass B\nbad_two\n@enduml\n");
    assert_eq!(pages["family"], "class");
    assert_eq!(pages["pageCount"], 2);
    let messages = pages["diagnostics"].to_string();
    assert!(messages.contains("bad_one") && messages.contains("bad_two"));
}

#[test]
fn unaligned_utf8_diagnostics_do_not_panic() {
    for source in [
        "/' a😀😀😀 '/\n@startuml\nAlice ->\n@enduml\n",
        "@startuml\r\nAlice -> Bob : 😀\r\nAlice ->\r\n@enduml\r\n",
    ] {
        assert_eq!(
            compiled(source)["diagnostics"][0]["code"],
            "E_ARROW_INVALID"
        );
        let render: Value = serde_json::from_str(&render_svgs_json(source)).expect("json");
        assert_eq!(render["error"]["code"], "E_ARROW_INVALID");
    }
}

#[test]
fn unknown_frontend_uses_the_compile_error_shape() {
    let json = compiled_with("@startuml\nA -> B\n@enduml\n", "bogus");
    assert_eq!(json["pageCount"], 0);
    assert_eq!(json["diagnostics"][0]["code"], "E_FRONTEND_UNKNOWN");
    assert!(json["diagnostics"][0].get("range").is_some());
}
