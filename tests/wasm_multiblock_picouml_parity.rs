//! Cross-surface parity tests for multi-block `@start...@end` page splitting
//! and `@startpicouml` auto-detection under `FrontendSelection::Auto`.
//!
//! Exercises identical inputs through the Rust CLI (`CARGO_BIN_EXE_puml`) and
//! the `puml` library pipeline API, complementing the `puml-wasm` crate unit
//! tests in `crates/puml-wasm/src/tests.rs`.

use assert_cmd::Command;
use puml::ast::DiagramKind;
use puml::{
    compile, compile_with_options, detect_diagram_family, parse_with_pipeline_options,
    preprocess_with_pipeline_options, render_source_to_svg, render_source_to_svgs, DiagramFamily,
    FrontendSelection, ParsePipelineOptions,
};
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

fn puml_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_puml"))
}

fn fixture(rel: &str) -> String {
    format!("{}/tests/fixtures/{rel}", env!("CARGO_MANIFEST_DIR"))
}

fn cli_multi_svgs(source: &str) -> Vec<String> {
    let out = puml_cmd()
        .args(["--multi", "-"])
        .write_stdin(source)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let json: Value = serde_json::from_slice(&out).expect("valid multi JSON array");
    json.as_array()
        .expect("multi output should be JSON array")
        .iter()
        .map(|entry| {
            entry["svg"]
                .as_str()
                .expect("each multi item must contain svg")
                .to_string()
        })
        .collect()
}

fn cli_single_svg(source: &str) -> String {
    let out = puml_cmd()
        .arg("-")
        .write_stdin(source)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out)
        .expect("valid UTF-8 SVG")
        .trim_end_matches('\n')
        .to_string()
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
fn multi_three_fixture_splits_into_three_unmerged_pages_matching_block_renders() {
    let src = fs::read_to_string(fixture("structure/multi_three.puml")).expect("load fixture");
    let cli_pages = cli_multi_svgs(&src);
    assert_eq!(cli_pages.len(), 3, "multi_three.puml must render 3 pages");

    assert!(
        cli_pages[0].contains(">A<")
            && cli_pages[0].contains(">B<")
            && cli_pages[0].contains("one")
    );
    assert!(
        !cli_pages[0].contains(">C<")
            && !cli_pages[0].contains("two")
            && !cli_pages[0].contains("three")
    );

    assert!(
        cli_pages[1].contains(">B<")
            && cli_pages[1].contains(">C<")
            && cli_pages[1].contains("two")
    );
    assert!(
        !cli_pages[1].contains(">A<")
            && !cli_pages[1].contains("one")
            && !cli_pages[1].contains("three")
    );

    assert!(
        cli_pages[2].contains(">C<")
            && cli_pages[2].contains(">A<")
            && cli_pages[2].contains("three")
    );
    assert!(
        !cli_pages[2].contains(">B<")
            && !cli_pages[2].contains("one")
            && !cli_pages[2].contains("two")
    );

    let expected = vec![
        render_source_to_svg("@startuml\nA -> B: one\n@enduml").expect("block 1"),
        render_source_to_svg("@startuml\nB -> C: two\n@enduml").expect("block 2"),
        render_source_to_svg("@startuml\nC -> A: three\n@enduml").expect("block 3"),
    ];
    assert_eq!(cli_pages, expected);

    let tmp = tempdir().expect("tempdir");
    let input = tmp.path().join("multi_three.puml");
    fs::write(&input, &src).expect("write temp fixture");
    puml_cmd()
        .arg(input.to_str().expect("utf8 path"))
        .assert()
        .success();

    for (idx, expected_svg) in expected.iter().enumerate() {
        let out_file = tmp.path().join(format!("multi_three-{}.svg", idx + 1));
        assert!(out_file.exists(), "missing {}", out_file.display());
        let actual_svg = fs::read_to_string(&out_file).expect("read rendered svg");
        assert_eq!(&actual_svg, expected_svg);
    }
}

#[test]
fn two_block_sequence_splits_into_two_pages_without_merging_participants() {
    let src =
        "@startuml\nAlice -> Bob: first\n@enduml\n\n@startuml\nCarol -> Dave: second\n@enduml\n";
    let cli_pages = cli_multi_svgs(src);
    assert_eq!(cli_pages.len(), 2);

    assert!(
        cli_pages[0].contains("Alice")
            && cli_pages[0].contains("Bob")
            && cli_pages[0].contains("first")
    );
    assert!(!cli_pages[0].contains("Carol") && !cli_pages[0].contains("Dave"));

    assert!(
        cli_pages[1].contains("Carol")
            && cli_pages[1].contains("Dave")
            && cli_pages[1].contains("second")
    );
    assert!(!cli_pages[1].contains("Alice") && !cli_pages[1].contains("Bob"));

    assert_eq!(
        cli_pages[0],
        render_source_to_svg("@startuml\nAlice -> Bob: first\n@enduml").expect("block 1")
    );
    assert_eq!(
        cli_pages[1],
        render_source_to_svg("@startuml\nCarol -> Dave: second\n@enduml").expect("block 2")
    );
}

#[test]
fn newpage_two_page_sequence_matches_across_cli_and_library_apis() {
    let src =
        "@startuml\nAlice -> Bob: page one\nnewpage Page Two\nCarol -> Dave: page two\n@enduml\n";

    let cli_pages = cli_multi_svgs(src);
    let lib_pages = render_source_to_svgs(src).expect("library render_source_to_svgs");
    let compiled = compile(src).expect("library compile");

    assert_eq!(cli_pages.len(), 2);
    assert_eq!(lib_pages.len(), 2);
    assert!(compiled.ok);
    assert_eq!(compiled.family, "sequence");
    assert_eq!(compiled.svg_pages.len(), 2);

    assert!(
        svg_text(&cli_pages[0]).contains("page one")
            && !svg_text(&cli_pages[0]).contains("page two")
    );
    assert!(
        svg_text(&cli_pages[1]).contains("page two")
            && !svg_text(&cli_pages[1]).contains("page one")
    );

    assert_eq!(cli_pages, lib_pages);
    assert_eq!(cli_pages, compiled.svg_pages);
}

#[test]
fn canonical_startpicouml_auto_detects_sequence_in_cli_and_library() {
    let src = "@startpicouml\nAlice -> Bob: Hello PicoUML\nBob --> Alice: Hi Pico\n@endpicouml\n";

    // CLI default dialect (Auto) via stdin — no `--dialect picouml`, no `.picouml` extension.
    let cli_svg = cli_single_svg(src);
    assert!(cli_svg.contains("<svg"));
    let cli_text = svg_text(&cli_svg);
    assert!(cli_text.contains("Alice"), "missing Alice in: {cli_text}");
    assert!(cli_text.contains("Bob"), "missing Bob in: {cli_text}");
    assert!(
        cli_text.contains("Hello PicoUML"),
        "missing Hello PicoUML in: {cli_text}"
    );
    assert!(
        cli_text.contains("Hi Pico"),
        "missing Hi Pico in: {cli_text}"
    );
    assert!(!cli_text.contains("@0"), "must not fall back to timing @0");
    assert!(
        !cli_text.contains("@10"),
        "must not fall back to timing @10"
    );

    // Library Auto pipeline APIs produce the exact same SVG and Sequence family.
    let auto_opts = ParsePipelineOptions::default();
    let doc = parse_with_pipeline_options(src, &auto_opts).expect("auto parse picouml");
    assert_eq!(doc.kind, DiagramKind::Sequence);
    assert_eq!(
        detect_diagram_family(src).expect("detect family"),
        DiagramFamily::Sequence
    );

    let lib_pages = render_source_to_svgs(src).expect("render_source_to_svgs picouml");
    assert_eq!(lib_pages.len(), 1);
    assert_eq!(lib_pages[0], cli_svg);

    let compiled = compile(src).expect("compile picouml under Auto");
    assert!(
        compiled.ok,
        "unexpected diagnostics: {:?}",
        compiled.diagnostics
    );
    assert_eq!(compiled.family, "sequence");
    assert_eq!(compiled.svg_pages, vec![cli_svg.clone()]);

    // Full constructs fixture with `.puml` extension works under CLI default Auto too.
    let full_path = fixture("picouml/valid_full_constructs.puml");
    let full_src = fs::read_to_string(&full_path).expect("read full constructs fixture");
    puml_cmd().args(["--check", &full_path]).assert().success();
    let full_cli_svg = cli_single_svg(&full_src);
    let full_lib_svg = render_source_to_svg(&full_src).expect("library full picouml");
    let full_text = svg_text(&full_cli_svg);
    assert!(full_text.contains("Alice") && full_text.contains("sync call"));
    assert!(!full_text.contains("@0"));
    assert_eq!(full_cli_svg, full_lib_svg);

    // Multi-block `@startpicouml` works under CLI `--multi` Auto without dialect flag.
    let two_pico = "@startpicouml\nAlice => Bob : first pico\n@endpicouml\n\n@startpicouml\nCarol ~> Dave : second pico\n@endpicouml\n";
    let two_pico_pages = cli_multi_svgs(two_pico);
    assert_eq!(two_pico_pages.len(), 2);
    assert!(
        svg_text(&two_pico_pages[0]).contains("first pico")
            && !svg_text(&two_pico_pages[0]).contains("second pico")
    );
    assert!(
        svg_text(&two_pico_pages[1]).contains("second pico")
            && !svg_text(&two_pico_pages[1]).contains("first pico")
    );

    // Explicit frontends remain unaffected.
    let explicit_plantuml = ParsePipelineOptions {
        frontend: FrontendSelection::Plantuml,
        ..ParsePipelineOptions::default()
    };
    let raw_preproc = preprocess_with_pipeline_options(src, &explicit_plantuml)
        .expect("explicit plantuml preprocess");
    assert!(
        raw_preproc.contains("@startpicouml"),
        "explicit Plantuml frontend must not auto-adapt @startpicouml"
    );

    let explicit_mermaid = ParsePipelineOptions {
        frontend: FrontendSelection::Mermaid,
        ..ParsePipelineOptions::default()
    };
    let mermaid_compiled =
        compile_with_options("sequenceDiagram\nAlice->>Bob: hi\n", &explicit_mermaid)
            .expect("explicit mermaid compile");
    assert!(mermaid_compiled.ok);
    assert_eq!(mermaid_compiled.family, "sequence");
}

#[test]
fn invalid_multiblock_and_invalid_picouml_fail_cleanly_across_cli_and_library() {
    // 1. Unclosed second block in multi-block input.
    let unclosed = "@startuml\nAlice -> Bob: ok\n@enduml\n@startuml\nCarol -> Dave\n";
    let unclosed_out = puml_cmd()
        .args(["--multi", "-"])
        .write_stdin(unclosed)
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    let unclosed_err = String::from_utf8_lossy(&unclosed_out);
    assert!(
        unclosed_err.contains("missing a closing @enduml"),
        "unexpected stderr: {unclosed_err}"
    );
    let lib_unclosed = parse_with_pipeline_options(unclosed, &ParsePipelineOptions::default())
        .expect_err("unclosed block must error");
    assert!(lib_unclosed.message.contains("unmatched"));

    // 2. Syntax error inside second block.
    let bad_second = "@startuml\nAlice -> Bob: ok\n@enduml\n@startuml\nCarol ->\n@enduml\n";
    let bad_out = puml_cmd()
        .args(["--multi", "-"])
        .write_stdin(bad_second)
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    let bad_err = String::from_utf8_lossy(&bad_out);
    assert!(
        bad_err.contains("E_ARROW_INVALID"),
        "unexpected stderr: {bad_err}"
    );

    // 3. Mixed @startpicouml/@enduml under default Auto dialect.
    let mixed = fs::read_to_string(fixture("picouml/invalid_mixed_markers.picouml"))
        .expect("read mixed markers fixture");
    let mixed_out = puml_cmd()
        .arg("-")
        .write_stdin(mixed.as_str())
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    let mixed_err = String::from_utf8_lossy(&mixed_out);
    assert!(
        mixed_err.contains("E_PICOUML_MARKER_MIXED"),
        "unexpected stderr: {mixed_err}"
    );

    let lib_mixed = parse_with_pipeline_options(&mixed, &ParsePipelineOptions::default())
        .expect_err("mixed picouml markers must fail under Auto");
    assert!(lib_mixed.message.contains("E_PICOUML_MARKER_MIXED"));

    let compiled_mixed = compile(&mixed).expect("compile mixed returns DTO");
    assert!(!compiled_mixed.ok);
    assert_eq!(
        compiled_mixed.diagnostics[0].code.as_deref(),
        Some("E_PICOUML_MARKER_MIXED")
    );

    // 4. Unterminated PicoUML block comment under Auto.
    let unterminated = "@startpicouml\n[/* unterminated\nAlice -> Bob\n@endpicouml\n";
    let unterminated_out = puml_cmd()
        .arg("-")
        .write_stdin(unterminated)
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    assert!(
        String::from_utf8_lossy(&unterminated_out).contains("E_PICOUML_BLOCK_COMMENT_UNTERMINATED")
    );

    let lib_unterminated =
        parse_with_pipeline_options(unterminated, &ParsePipelineOptions::default())
            .expect_err("unterminated picouml comment must error");
    assert!(lib_unterminated
        .message
        .contains("E_PICOUML_BLOCK_COMMENT_UNTERMINATED"));

    // 5. Invalid arrow syntax inside @startpicouml under Auto.
    let bad_pico = "@startpicouml\nAlice ->\n@endpicouml\n";
    let bad_pico_out = puml_cmd()
        .arg("-")
        .write_stdin(bad_pico)
        .assert()
        .code(1)
        .get_output()
        .stderr
        .clone();
    assert!(String::from_utf8_lossy(&bad_pico_out).contains("E_ARROW_INVALID"));

    let lib_bad_pico = parse_with_pipeline_options(bad_pico, &ParsePipelineOptions::default())
        .expect_err("invalid arrow inside @startpicouml must error");
    assert!(lib_bad_pico.message.contains("E_ARROW_INVALID"));
}
