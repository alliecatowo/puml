//! Integration tests for the sequence palette and `--style`.
//!
//! Verifies that:
//! 1. Omitting `--style` gives PlantUML's palette, identical to `--style plantuml`
//!    and to the committed baselines; `--style puml` gives PUML's own.
//! 2. Explicit `!theme` (including light `!theme spacelab`, dark `!theme blueprint`,
//!    `!theme plain` excepted, which means no theme), explicit `skinparam` (`16_all_colors.puml`), `monochrome`, and
//!    `<style>` overrides take precedence via `SequenceStyleSources` — making
//!    `02_spacelab.puml` and `16_all_colors.puml` 100% byte-identical between
//!    `--style puml` and `--style plantuml`.
//! 3. `--style plantuml` produces exact PlantUML 1.2026.3 hex color palettes across
//!    basic diagrams, participants/roles, alt/opt/loop/ref fragments, notes, boxes,
//!    activations, virtual endpoints, lifecycle markers, structures, and metadata
//!    while preserving 100% identical `viewBox` and layout geometry.
//! 4. Non-sequence diagrams and `apply_style_mode` `None`-arm dispatch stay untouched.

use puml::theme::{SequenceStyle, StyleMode, StyleSource};
use puml::{
    normalize_family, parse, render_artifact_pages_from_model, render_source_to_svg,
    NormalizedDocument,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn run_cli_file(path: &Path, extra_args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_puml"))
        .args(extra_args)
        .arg(path)
        .args(["-o", "-"])
        .output()
        .expect("failed to run puml binary");
    assert!(
        output.status.success(),
        "puml failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("SVG output must be UTF-8")
}

fn run_cli_source(src: &str, extra_args: &[&str]) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let input = dir.path().join("diagram.puml");
    fs::write(&input, src).expect("write input puml");
    run_cli_file(&input, extra_args)
}

fn render_sequence_via_library_plantuml(src: &str) -> String {
    let doc = parse(src).expect("parse should succeed");
    let mut normalized = normalize_family(doc).expect("normalize should succeed");
    let NormalizedDocument::Sequence(ref mut seq) = normalized else {
        panic!("expected sequence document");
    };
    seq.style.apply_plantuml_style_mode();
    let pages = render_artifact_pages_from_model(&normalized);
    assert_eq!(pages.len(), 1, "expected single-page sequence SVG");
    pages.into_iter().next().unwrap().svg
}

fn extract_viewbox(svg: &str) -> &str {
    let marker = "viewBox=\"";
    let start = svg.find(marker).expect("SVG must contain viewBox") + marker.len();
    let end = svg[start..].find('"').expect("closing quote for viewBox");
    &svg[start..start + end]
}

fn count_svg_child_elements(svg: &str) -> usize {
    let mut count = 0usize;
    let bytes = svg.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' && i + 1 < bytes.len() {
            let next = bytes[i + 1];
            if next != b'/' && next != b'!' && next != b'?' {
                let tag_start = i + 1;
                let mut tag_end = tag_start;
                while tag_end < bytes.len()
                    && !matches!(bytes[tag_end], b' ' | b'>' | b'/' | b'\t' | b'\n')
                {
                    tag_end += 1;
                }
                let tag = &svg[tag_start..tag_end];
                if tag != "svg" {
                    count += 1;
                }
            }
        }
        i += 1;
    }
    count
}

fn extract_text_elements(svg: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = svg;
    while let Some(start) = rest.find("<text ") {
        let from_tag = &rest[start..];
        let end = from_tag.find("</text>").expect("closing </text>");
        out.push(&from_tag[..end + "</text>".len()]);
        rest = &from_tag[end + "</text>".len()..];
    }
    out
}

fn extract_text_labels(svg: &str) -> Vec<&str> {
    extract_text_elements(svg)
        .into_iter()
        .map(|el| {
            let open_end = el.find('>').expect("end of <text ...>");
            let close_start = el.rfind("</text>").expect("closing </text>");
            &el[open_end + 1..close_start]
        })
        .collect()
}

fn extract_hex_colors(svg: &str) -> BTreeSet<String> {
    let mut colors = BTreeSet::new();
    let bytes = svg.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let start = i;
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                i += 1;
            }
            let len = i - start - 1;
            if matches!(len, 3 | 4 | 6 | 8) {
                colors.insert(svg[start..i].to_ascii_lowercase());
            }
        } else {
            i += 1;
        }
    }
    colors
}

/// Strip paint attributes (`fill="..."`, `stroke="..."`) so geometry and
/// structure can be compared for strict layout invariance between modes.
fn strip_paint_attrs(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len());
    let mut rest = svg;
    while !rest.is_empty() {
        let next_fill = rest.find(" fill=\"");
        let next_stroke = rest.find(" stroke=\"");
        let next = match (next_fill, next_stroke) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(pos) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos]);
        let after_prefix = &rest[pos + 1..];
        let quote_start = after_prefix.find('"').expect("opening quote");
        let after_open = &after_prefix[quote_start + 1..];
        let quote_end = after_open.find('"').expect("closing quote");
        rest = &after_open[quote_end + 1..];
    }
    out
}

fn hex_set(colors: &[&str]) -> BTreeSet<String> {
    colors.iter().map(|c| c.to_ascii_lowercase()).collect()
}

#[test]
fn default_cli_matches_style_plantuml_across_representative_fixtures() {
    let fixtures = [
        ("tests/fixtures/basic/hello.puml", None),
        (
            "docs/examples/sequence/01_basic.puml",
            Some("docs/examples/sequence/01_basic.svg"),
        ),
        (
            "docs/examples/sequence/02_participants.puml",
            Some("docs/examples/sequence/02_participants.svg"),
        ),
        (
            "docs/examples/sequence/05_alt_opt_loop.puml",
            Some("docs/examples/sequence/05_alt_opt_loop.svg"),
        ),
        (
            "docs/examples/sequence/07_notes.puml",
            Some("docs/examples/sequence/07_notes.svg"),
        ),
        (
            "docs/examples/sequence/09_box.puml",
            Some("docs/examples/sequence/09_box.svg"),
        ),
        (
            "docs/examples/themes/02_spacelab.puml",
            Some("docs/examples/themes/02_spacelab.svg"),
        ),
        (
            "docs/examples/skinparams/16_all_colors.puml",
            Some("docs/examples/skinparams/16_all_colors.svg"),
        ),
    ];

    for (rel_puml, rel_baseline_svg) in fixtures {
        let puml_path = repo_path(rel_puml);
        let src = fs::read_to_string(&puml_path).expect("read fixture");
        let cli_default = run_cli_file(&puml_path, &[]);
        let cli_plantuml = run_cli_file(&puml_path, &["--style", "plantuml"]);
        let lib_default = render_source_to_svg(&src).expect("lib render");

        assert_eq!(
            cli_default, cli_plantuml,
            "default CLI and --style plantuml must match for {rel_puml}"
        );
        assert_eq!(
            cli_default, lib_default,
            "default CLI and library render must match for {rel_puml}"
        );
        if let Some(rel_svg) = rel_baseline_svg {
            let baseline = fs::read_to_string(repo_path(rel_svg)).expect("read committed SVG");
            assert_eq!(
                cli_default, baseline,
                "default CLI must match committed baseline {rel_svg}"
            );
        }
    }
}

#[test]
fn style_puml_keeps_the_puml_palette_for_unthemed_sequences() {
    let hello = repo_path("tests/fixtures/basic/hello.puml");
    let svg = run_cli_file(&hello, &["--style", "puml"]);
    assert_eq!(
        extract_hex_colors(&svg),
        hex_set(&["#111", "#111111", "#555", "#f6f6f6"])
    );
}

#[test]
fn theme_spacelab_and_explicit_skinparams_are_byte_identical_across_style_modes() {
    let identical_cases = [
        "docs/examples/themes/02_spacelab.puml",
        "docs/examples/skinparams/16_all_colors.puml",
    ];
    for rel_path in identical_cases {
        let path = repo_path(rel_path);
        let puml_svg = run_cli_file(&path, &["--style", "puml"]);
        let plantuml_svg = run_cli_file(&path, &["--style", "plantuml"]);
        assert_eq!(
            plantuml_svg, puml_svg,
            "{rel_path} must be 100% byte-identical between --style puml and --style plantuml"
        );
    }

    // Confirm 02_spacelab keeps PUML's light-theme #111111 participant text (no #000000 leak).
    let spacelab = run_cli_file(
        &repo_path("docs/examples/themes/02_spacelab.puml"),
        &["--style", "plantuml"],
    );
    assert!(spacelab.contains("fill=\"#111111\">Alice</text>"));
    assert!(!spacelab.contains("#000000"));
    assert!(!spacelab.contains("#181818"));
    assert!(!spacelab.contains("#e2e2f0"));

    // Confirm !theme blueprint and skinparam monochrome also stay byte-identical.
    let preserved_sources = [
        "@startuml\n!theme blueprint\nAlice -> Bob: Hello\nBob --> Alice: World\n@enduml\n",
        "@startuml\nskinparam monochrome true\nAlice -> Bob: Mono\nnote right of Bob: note\n@enduml\n",
        "@startuml\nskinparam monochrome reverse\nAlice -> Bob: Reverse\n@enduml\n",
    ];
    for src in preserved_sources {
        let puml_svg = run_cli_source(src, &["--style", "puml"]);
        let plantuml_svg = run_cli_source(src, &["--style", "plantuml"]);
        assert_eq!(
            plantuml_svg, puml_svg,
            "theme/monochrome source must stay byte-identical under --style plantuml:\n{src}"
        );
    }
}

#[test]
fn style_plantuml_matches_exact_palettes_and_preserves_layout_on_corpus_fixtures() {
    let cases: &[(&str, &[&str])] = &[
        (
            "tests/fixtures/basic/hello.puml",
            &["#000000", "#181818", "#e2e2f0"],
        ),
        (
            "docs/examples/sequence/01_basic.puml",
            &["#000000", "#181818", "#e2e2f0"],
        ),
        (
            "docs/examples/basic_hello.puml",
            &["#000000", "#181818", "#e2e2f0"],
        ),
        (
            "docs/examples/sequence/02_participants.puml",
            &["#000000", "#181818", "#e2e2f0"],
        ),
        (
            "docs/examples/sequence/05_alt_opt_loop.puml",
            &["#000000", "#181818", "#e2e2f0", "#eeeeee"],
        ),
        (
            "docs/examples/sequence/07_notes.puml",
            &["#000000", "#181818", "#e2e2f0", "#feffdd"],
        ),
        (
            "docs/examples/sequence/09_box.puml",
            &["#000000", "#181818", "#e0f2fe", "#e2e2f0", "#fde68a"],
        ),
    ];

    for (rel_path, expected_colors) in cases {
        let path = repo_path(rel_path);
        let src = fs::read_to_string(&path).expect("read fixture");
        let puml_svg = run_cli_file(&path, &["--style", "puml"]);
        let plantuml_svg = run_cli_file(&path, &["--style", "plantuml"]);
        let lib_plantuml_svg = render_sequence_via_library_plantuml(&src);

        assert_eq!(
            plantuml_svg, lib_plantuml_svg,
            "CLI and library helper must match for {rel_path}"
        );
        assert_eq!(
            extract_viewbox(&plantuml_svg),
            extract_viewbox(&puml_svg),
            "viewBox must be invariant for {rel_path}"
        );
        assert_eq!(
            count_svg_child_elements(&plantuml_svg),
            count_svg_child_elements(&puml_svg),
            "element count must be invariant for {rel_path}"
        );
        assert_eq!(
            extract_text_labels(&plantuml_svg),
            extract_text_labels(&puml_svg),
            "text labels must be invariant for {rel_path}"
        );
        assert_eq!(
            strip_paint_attrs(&plantuml_svg),
            strip_paint_attrs(&puml_svg),
            "geometry/structure must be 100% layout-invariant for {rel_path}"
        );
        assert_eq!(
            extract_hex_colors(&plantuml_svg),
            hex_set(expected_colors),
            "exact PlantUML 1.2026.3 hex color set mismatch for {rel_path}"
        );

        for el in extract_text_elements(&plantuml_svg) {
            assert_eq!(
                el.matches("fill=\"#000000\"").count(),
                1,
                "expected single explicit fill=\"#000000\" in {el} ({rel_path})"
            );
            let open_tag = &el[..el.find('>').unwrap()];
            assert_eq!(
                open_tag.matches("fill=").count(),
                1,
                "must not emit duplicate fill attributes in {open_tag} ({rel_path})"
            );
        }
    }
}

#[test]
fn style_plantuml_covers_all_roles_boxes_refs_activations_lifecycle_structures_and_metadata() {
    // 1. All 7 shaped participant roles map to #e2e2f0 / #181818 with zero PUML tints.
    let roles_src = "\
@startuml
actor A
boundary B
control C
entity E
database D
collections Col
queue Q
A -> B: step 1
B -> C: step 2
C -> E: step 3
E -> D: step 4
D -> Col: step 5
Col -> Q: step 6
@enduml
";
    let roles_puml = run_cli_source(roles_src, &["--style", "puml"]);
    let roles_plantuml = run_cli_source(roles_src, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&roles_plantuml),
        strip_paint_attrs(&roles_puml)
    );
    assert_eq!(
        extract_hex_colors(&roles_plantuml),
        hex_set(&["#000000", "#181818", "#e2e2f0"])
    );

    // 2. Uncolored `box` gets #dddddd fill, #181818 border, #000000 title.
    let box_src = "\
@startuml
box \"Internal\"
participant Alice
participant Bob
end box
Alice -> Bob: ping
@enduml
";
    let box_svg = run_cli_source(box_src, &["--style", "plantuml"]);
    assert!(box_svg.contains("fill=\"#dddddd\" stroke=\"#181818\""));
    assert!(box_svg.contains("fill=\"#000000\">Internal</text>"));
    assert_eq!(
        extract_hex_colors(&box_svg),
        hex_set(&["#000000", "#181818", "#dddddd", "#e2e2f0"])
    );

    // 3. `ref` box uses #ffffff body, #eeeeee tab, #181818 border, #000000 text.
    let ref_path = repo_path("docs/examples/sequence/08_ref.puml");
    let ref_puml = run_cli_file(&ref_path, &["--style", "puml"]);
    let ref_plantuml = run_cli_file(&ref_path, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&ref_plantuml),
        strip_paint_attrs(&ref_puml)
    );
    assert_eq!(
        extract_hex_colors(&ref_plantuml),
        hex_set(&["#000000", "#181818", "#e2e2f0", "#eeeeee", "#ffffff"])
    );

    // 4. Activation boxes keep #ffffff fill and #181818 border.
    let act_path = repo_path("docs/examples/sequence/11_activation.puml");
    let act_puml = run_cli_file(&act_path, &["--style", "puml"]);
    let act_plantuml = run_cli_file(&act_path, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&act_plantuml),
        strip_paint_attrs(&act_puml)
    );
    assert!(act_plantuml.contains("fill=\"#ffffff\" stroke=\"#181818\""));
    assert_eq!(
        extract_hex_colors(&act_plantuml),
        hex_set(&["#000000", "#181818", "#e2e2f0", "#ffffff"])
    );

    // 5. Lifecycle markers: create uses the participant paint, destroy uses PlantUML's
    // #a80036 cross, and no PUML green/red tints remain.
    let life_path = repo_path("docs/examples/sequence/12_create_destroy.puml");
    let life_puml = run_cli_file(&life_path, &["--style", "puml"]);
    let life_plantuml = run_cli_file(&life_path, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&life_plantuml),
        strip_paint_attrs(&life_puml)
    );
    assert_eq!(
        extract_hex_colors(&life_plantuml),
        hex_set(&["#000000", "#181818", "#a80036", "#e2e2f0"])
    );

    // 6. Dividers, delays, and separators use #181818 strokes and #000000 text.
    let struct_path =
        repo_path("tests/fixtures/structure/valid_separator_delay_divider_spacer.puml");
    let struct_puml = run_cli_file(&struct_path, &["--style", "puml"]);
    let struct_plantuml = run_cli_file(&struct_path, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&struct_plantuml),
        strip_paint_attrs(&struct_puml)
    );
    assert_eq!(
        extract_hex_colors(&struct_plantuml),
        hex_set(&["#000000", "#181818", "#e2e2f0"])
    );

    // 7. Header, title, caption, footer, and legend use #000000 text, #dddddd legend fill, #181818 border.
    let meta_path = repo_path("tests/fixtures/notes/valid_multiline_blocks.puml");
    let meta_puml = run_cli_file(&meta_path, &["--style", "puml"]);
    let meta_plantuml = run_cli_file(&meta_path, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&meta_plantuml),
        strip_paint_attrs(&meta_puml)
    );
    assert!(meta_plantuml.contains("fill=\"#dddddd\" stroke=\"#181818\""));
    assert_eq!(
        extract_hex_colors(&meta_plantuml),
        hex_set(&["#000000", "#181818", "#dddddd", "#e2e2f0", "#feffdd"])
    );

    // 8. Virtual endpoints use #181818 instead of hardcoded #111.
    let virtual_src = "\
@startuml
participant Alice
[ -> Alice: incoming
[o -> Alice: circle in
[x -> Alice: cross in
[*] -> Alice: filled in
? -> Alice: short in
Alice -> ]: outgoing
@enduml
";
    let virtual_puml = run_cli_source(virtual_src, &["--style", "puml"]);
    let virtual_plantuml = run_cli_source(virtual_src, &["--style", "plantuml"]);
    assert_eq!(
        strip_paint_attrs(&virtual_plantuml),
        strip_paint_attrs(&virtual_puml)
    );
    assert_eq!(
        extract_hex_colors(&virtual_plantuml),
        hex_set(&["#000000", "#181818", "#e2e2f0"])
    );
}

#[test]
fn style_plantuml_respects_source_provenance_for_skinparam_and_style_blocks() {
    // 1. Explicit skinparam matching PUML's default hex (#f6f6f6) or PlantUML's #181818
    //    must STILL be preserved because its StyleSource is SkinParam, not Default.
    let explicit_same_hex_src = "\
@startuml
skinparam ParticipantBackgroundColor #f6f6f6
skinparam ArrowColor #181818
Alice -> Bob: explicit
@enduml
";
    let explicit_svg = run_cli_source(explicit_same_hex_src, &["--style", "plantuml"]);
    assert!(explicit_svg.contains("fill=\"#f6f6f6\" stroke=\"#181818\""));
    assert!(explicit_svg.contains("fill=\"#181818\">explicit</text>"));
    assert!(!explicit_svg.contains("#e2e2f0"));

    // 2. Partial skinparam overrides keep explicit slots while unset slots map to PlantUML.
    let partial_src = "\
@startuml
skinparam ParticipantBackgroundColor #abcdef
skinparam ArrowColor #ff0000
Alice -> Bob: request
Bob --> Alice: response
@enduml
";
    let partial_svg = run_cli_source(partial_src, &["--style", "plantuml"]);
    assert!(partial_svg.contains("fill=\"#abcdef\" stroke=\"#181818\""));
    assert!(partial_svg.contains("stroke=\"#ff0000\" stroke-width=\"1.5\""));
    assert!(partial_svg.contains("fill=\"#ff0000\">request</text>"));
    assert!(partial_svg.contains("stroke=\"#181818\" stroke-width=\"1\" stroke-dasharray=\"6 4\""));
    assert!(partial_svg.contains("fill=\"#000000\">Alice</text>"));

    // 3. Dark participant skinparam without explicit font color keeps white text.
    let dark_bg_src = "\
@startuml
skinparam ParticipantBackgroundColor #112233
Alice -> Bob: ping
@enduml
";
    let dark_bg_svg = run_cli_source(dark_bg_src, &["--style", "plantuml"]);
    assert!(dark_bg_svg.contains("fill=\"#112233\" stroke=\"#181818\""));
    assert!(dark_bg_svg.contains("fill=\"#ffffff\">Alice</text>"));
    assert!(dark_bg_svg.contains("fill=\"#000000\">ping</text>"));

    // 4. <style> block overrides win while unset lifeline still maps #555 -> #181818.
    let style_block_path = repo_path("docs/examples/sequence/49_style_block_min_slice.puml");
    let style_svg = run_cli_file(&style_block_path, &["--style", "plantuml"]);
    assert!(style_svg.contains("fill=\"#d9ead3\" stroke=\"#274e13\""));
    assert!(style_svg.contains("fill=\"#274e13\">Alice</text>"));
    assert!(style_svg.contains("stroke=\"#0b5394\""));
    assert!(style_svg.contains("fill=\"#0b5394\">style block</text>"));
    assert!(style_svg.contains("fill=\"#fff2cc\" stroke=\"#7f6000\""));
    assert!(style_svg.contains("stroke=\"#181818\" stroke-width=\"1\" stroke-dasharray=\"6 4\""));
    assert!(!style_svg.contains("#e2e2f0"));
    assert!(!style_svg.contains("#feffdd"));

    // 5. Creole & multi-line labels emit single explicit fill="#000000" without duplicates.
    let creole_src = "\
@startuml
Alice -> Bob: **bold**\\nsecond line
@enduml
";
    let creole_svg = run_cli_source(creole_src, &["--style", "plantuml"]);
    for el in extract_text_elements(&creole_svg) {
        assert_eq!(el.matches("fill=\"#000000\"").count(), 1, "in {el}");
        let open_tag = &el[..el.find('>').unwrap()];
        assert_eq!(
            open_tag.matches("fill=").count(),
            1,
            "duplicate fill on {open_tag}"
        );
    }
}

#[test]
fn non_sequence_families_under_style_plantuml_do_not_corrupt_family_style() {
    // Regression check for `apply_style_mode` None-arm dispatch: non-class/non-component
    // families must render cleanly and remain byte-identical under `--style plantuml`.
    let untouched_families = [
        "@startuml\n[*] --> Active\nActive --> [*]\n@enduml\n",
        "@startuml\nstart\n:Work;\nstop\n@enduml\n",
        "@startmindmap\n* Root\n** Child\n@endmindmap\n",
    ];
    for src in untouched_families {
        let puml_svg = run_cli_source(src, &["--style", "puml"]);
        let plantuml_svg = run_cli_source(src, &["--style", "plantuml"]);
        assert_eq!(
            plantuml_svg, puml_svg,
            "non-chrome family must remain identical under --style plantuml:\n{src}"
        );
    }

    // Class and component diagrams render cleanly under both modes with invariant layout.
    let chrome_families = [
        "@startuml\nclass Foo {\n  +id: int\n}\nclass Bar\nFoo --> Bar\n@enduml\n",
        "@startuml\ncomponent Api\ncomponent Db\nApi --> Db\n@enduml\n",
    ];
    for src in chrome_families {
        let puml_svg = run_cli_source(src, &["--style", "puml"]);
        let plantuml_svg = run_cli_source(src, &["--style", "plantuml"]);
        assert_eq!(extract_viewbox(&plantuml_svg), extract_viewbox(&puml_svg));
    }
}

#[test]
fn sequence_style_sources_and_apply_helper_enforce_precedence_and_idempotency() {
    let mut style = SequenceStyle::default();
    assert_eq!(style.style_mode, StyleMode::Puml);
    assert!(!style.sources.theme_active);
    assert_eq!(style.sources.arrow_color, StyleSource::Default);
    assert_eq!(style.participant_font_color_resolved(), "#111111");
    assert_eq!(style.message_font_color_resolved(), "#111");

    style.apply_plantuml_style_mode();
    assert_eq!(style.style_mode, StyleMode::Plantuml);
    assert_eq!(style.participant_background_color, "#e2e2f0");
    assert_eq!(style.participant_border_color, "#181818");
    assert_eq!(style.arrow_color, "#181818");
    assert_eq!(style.lifeline_border_color, "#181818");
    assert_eq!(style.note_background_color, "#feffdd");
    assert_eq!(style.note_border_color, "#181818");
    assert_eq!(style.group_border_color, "#181818");
    assert_eq!(style.participant_font_color_resolved(), "#000000");
    assert_eq!(style.message_font_color_resolved(), "#000000");

    // Calling twice is idempotent.
    let snapshot_bg = style.participant_background_color.clone();
    style.apply_plantuml_style_mode();
    assert_eq!(style.participant_background_color, snapshot_bg);
    assert_eq!(style.participant_font_color_resolved(), "#000000");
    assert_eq!(style.message_font_color_resolved(), "#000000");

    // Theme-active style is never mutated by apply_plantuml_style_mode().
    let mut themed = SequenceStyle {
        participant_background_color: "#edf3f8".to_string(),
        arrow_color: "#2f4f6f".to_string(),
        ..SequenceStyle::default()
    };
    themed.mark_theme_preset();
    themed.apply_plantuml_style_mode();
    assert!(!themed.plantuml_palette_active());
    assert_eq!(themed.participant_background_color, "#edf3f8");
    assert_eq!(themed.arrow_color, "#2f4f6f");
    assert_eq!(themed.participant_font_color_resolved(), "#111111");
    assert_eq!(themed.message_font_color_resolved(), "#2f4f6f");
}

#[test]
fn rejected_skinparam_color_keeps_default_provenance_and_plantuml_paint() {
    // A value the classifier rejects is never applied, so the slot stays
    // `Default` and still receives the PlantUML colour.
    let src = "\
@startuml
skinparam ParticipantBackgroundColor #zz
Alice -> Bob: rejected
@enduml
";
    let svg = run_cli_source(src, &["--style", "plantuml"]);
    assert!(svg.contains("fill=\"#e2e2f0\" stroke=\"#181818\""));
    assert!(!svg.contains("#f6f6f6"));
}
