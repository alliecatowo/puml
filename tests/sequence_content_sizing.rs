//! Content-driven sequence column sizing and geometric regression contracts (#88).

use std::fs;
use std::path::PathBuf;

use puml::layout;
use puml::normalize;
use puml::parser::parse;
use puml::scene::{LayoutOptions, TextOverflowPolicy};

fn repo_file(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn layout_src(src: &str, options: LayoutOptions) -> puml::scene::Scene {
    let doc = parse(src).expect("sequence fixture should parse");
    let model = normalize::normalize(doc).expect("sequence fixture should normalize");
    layout::layout(&model, options)
}

fn svg_viewbox(svg: &str) -> (i32, i32) {
    let doc = roxmltree::Document::parse(svg).expect("rendered output must be valid XML/SVG");
    let vb: Vec<i32> = doc
        .root_element()
        .attribute("viewBox")
        .expect("root <svg> must have viewBox")
        .split_whitespace()
        .map(|part| part.parse::<i32>().expect("integer viewBox component"))
        .collect();
    assert_eq!(vb.len(), 4, "viewBox must have 4 components");
    (vb[2], vb[3])
}

#[test]
fn promoted_sequence_targets_stay_within_oracle_viewbox_bands() {
    let hello_svg = puml::render_source_to_svg(&repo_file("tests/fixtures/basic/hello.puml"))
        .expect("hello.puml should render");
    let basic_svg = puml::render_source_to_svg(&repo_file("docs/examples/sequence/01_basic.puml"))
        .expect("01_basic.puml should render");

    let (hello_w, hello_h) = svg_viewbox(&hello_svg);
    let (basic_w, basic_h) = svg_viewbox(&basic_svg);

    // PlantUML 1.2026.3 reference dimensions:
    //   hello.puml:    115x151 -> <=10% band W:[103,127], H:[135,167]
    //   01_basic.puml: 136x151 -> <=10% band W:[122,150], H:[135,167]
    assert!(
        (103..=127).contains(&hello_w) && (135..=167).contains(&hello_h),
        "hello.puml viewBox {hello_w}x{hello_h} should stay within <=10% of PlantUML 115x151"
    );
    assert!(
        (122..=150).contains(&basic_w) && (135..=167).contains(&basic_h),
        "01_basic.puml viewBox {basic_w}x{basic_h} should stay within <=10% of PlantUML 136x151"
    );
    assert!(
        basic_w > hello_w,
        "wider message label ('Hi there' vs 'hello') should expand canvas width ({basic_w} vs {hello_w})"
    );
}

#[test]
fn narrow_single_and_short_participants_stay_compact_and_positive() {
    let single = layout_src(
        "@startuml\nparticipant A\n@enduml\n",
        LayoutOptions::default(),
    );
    assert_eq!(single.participants.len(), 1);
    assert!(
        single.width < 120 && single.width >= 48,
        "single participant should size to content without a 200px void, got width={}",
        single.width
    );
    assert!(single.participants[0].x >= 8);
    assert_eq!(
        single.lifelines[0].x,
        single.participants[0].x + single.participants[0].width / 2
    );

    let short = layout_src("@startuml\nA -> B : x\n@enduml\n", LayoutOptions::default());
    assert_eq!(short.participants.len(), 2);
    assert!(short.participants[0].x + short.participants[0].width < short.participants[1].x);
    assert!(
        short.width < 130,
        "two 1-char participants with 1-char label should remain compact, got {}",
        short.width
    );
}

#[test]
fn multi_participant_ordering_wrapping_and_multihop_spacing_are_preserved() {
    let src = "@startuml\n\
participant A\n\
participant \"Long Participant Name That Wraps\" as LongP\n\
participant B\n\
participant C\n\
A -> C : spans across three intervals cleanly\n\
A -> B : short\n\
B -> C : very_long_adjacent_message_label_that_must_wrap_without_overflow\n\
@enduml\n";

    let wrapped = layout_src(src, LayoutOptions::default());
    assert_eq!(wrapped.participants.len(), 4);
    for pair in wrapped.participants.windows(2) {
        assert!(
            pair[0].x + pair[0].width < pair[1].x,
            "participants must remain strictly left-to-right non-overlapping: {} ({}..{}) vs {} ({})",
            pair[0].id,
            pair[0].x,
            pair[0].x + pair[0].width,
            pair[1].id,
            pair[1].x
        );
    }
    assert!(
        wrapped.participants[1].display_lines.len() > 1,
        "long participant name should wrap under WrapAndGrow"
    );
    assert!(
        wrapped.messages[2].label_lines.len() > 1,
        "long adjacent message label should cap spacing and wrap"
    );

    let ellipsis = layout_src(
        src,
        LayoutOptions {
            text_overflow_policy: TextOverflowPolicy::EllipsisSingleLine,
            ..LayoutOptions::default()
        },
    );
    assert_eq!(ellipsis.participants[1].display_lines.len(), 1);
    assert!(ellipsis.participants[1].display_lines[0].ends_with('…'));
}

#[test]
fn note_left_of_first_participant_does_not_clip_rightmost_participant() {
    let src = "@startuml\n\
Alice -> Bob : hi\n\
note left of Alice\n\
  wide left-side note forcing x-shift\n\
end note\n\
@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let rightmost = scene
        .participants
        .iter()
        .chain(scene.footboxes.iter())
        .map(|p| p.x + p.width)
        .max()
        .expect("participants exist");
    assert!(
        scene.width >= rightmost + LayoutOptions::default().margin,
        "scene width ({}) must include shifted rightmost participant ({rightmost}) plus margin",
        scene.width
    );
    assert!(scene.notes[0].x >= LayoutOptions::default().margin);
}

#[test]
fn left_virtual_endpoint_on_narrow_participant_preserves_wrap_budget() {
    let src = "@startuml\nparticipant A\n[*] -> A : incoming_payload_label_that_wraps\n@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let lines = &scene.messages[0].label_lines;
    assert!(
        lines.len() <= 5 && lines.iter().any(|l| l.chars().count() >= 6),
        "left virtual endpoint should not collapse to 1-char lines on narrow first participant: {lines:?}"
    );
    assert!(scene.messages[0].x1 >= LayoutOptions::default().margin);
}

#[test]
fn self_loop_clears_neighbor_lifeline_and_divider_matches_actual_span() {
    let src = "@startuml\n\
A -> A : ping\n\
== Phase 2 ==\n\
A -> B : go\n\
@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let a_cx = scene.lifelines[0].x;
    let b_cx = scene.lifelines[1].x;
    assert!(
        b_cx - a_cx >= 56,
        "self-loop (44px) needs clearance from neighbor lifeline (gap={})",
        b_cx - a_cx
    );
    assert_eq!(scene.structures.len(), 1);
    assert!(
        scene.structures[0].x2 <= scene.width - LayoutOptions::default().margin,
        "divider right edge ({}) should stay within canvas width ({})",
        scene.structures[0].x2,
        scene.width
    );
}

#[test]
fn participant_box_group_stays_inside_vertical_viewbox() {
    let src = "@startuml\n\
box \"Core Services\" #eef2ff\n\
  participant API\n\
  participant DB\n\
end box\n\
participant Client\n\
Client -> API : req\n\
API -> DB : sql\n\
@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let box_group = scene
        .groups
        .iter()
        .find(|g| g.kind == "box")
        .expect("box group should be laid out");
    assert!(
        box_group.y >= LayoutOptions::default().margin,
        "box header top ({}) should not clip above top margin",
        box_group.y
    );
    assert!(
        box_group.y + box_group.height <= scene.height,
        "box bottom ({}) should not clip below scene height ({})",
        box_group.y + box_group.height,
        scene.height
    );
}

#[test]
fn header_and_title_baselines_clear_top_edge_and_participants() {
    let src = "@startuml\nheader Service Spec\ntitle Order Processing Flow\nactor Customer\nCustomer -> API : create\n@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let header = scene.header.as_ref().expect("header should exist");
    let title = scene.title.as_ref().expect("title should exist");
    assert!(
        header.y >= 16,
        "12px header baseline ({}) must clear top edge",
        header.y
    );
    assert!(
        title.y >= header.y + 20,
        "18px title baseline ({}) must clear header ({})",
        title.y,
        header.y
    );
    assert!(
        scene.participants[0].y >= title.y + 18,
        "participant boxes (y={}) must clear 18px title baseline ({})",
        scene.participants[0].y,
        title.y
    );
}

#[test]
fn adversarial_padding_negative_margin_and_empty_diagram_never_panic() {
    let empty = layout::layout(
        &puml::model::SequenceDocument::default(),
        LayoutOptions {
            margin: -50,
            ..LayoutOptions::default()
        },
    );
    assert!(empty.width >= 40 && empty.height > 0);

    let huge_padding = "@startuml\n\
skinparam participantPadding 2147483647\n\
skinparam boxPadding 2147483647\n\
box \"Extreme\" #eef2ff\n\
  participant A\n\
end box\n\
participant B\n\
participant C\n\
participant D\n\
A -> D : wide span\n\
@enduml\n";
    let scene = layout_src(huge_padding, LayoutOptions::default());
    assert!(scene.width > 0 && scene.height > 0);
    for pair in scene.participants.windows(2) {
        assert!(pair[0].x < pair[1].x);
    }
}

#[test]
fn return_with_autonumber_and_long_narrow_box_title_stay_unclipped() {
    let src = "@startuml\n\
autonumber \"[000]\"\n\
box \"Core Authentication Services\" #eef2ff\n\
  participant A\n\
end box\n\
participant B\n\
A -> B : call\n\
activate B\n\
return response\n\
B -> A : follow up\n\
@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let box_group = scene
        .groups
        .iter()
        .find(|g| g.kind == "box")
        .expect("box group exists");
    assert!(
        box_group.width >= 200,
        "box width ({}) should fit its title 'Core Authentication Services'",
        box_group.width
    );
    assert!(
        scene.width >= box_group.x + box_group.width + LayoutOptions::default().margin,
        "scene width ({}) must enclose wide box title ({}..{})",
        scene.width,
        box_group.x,
        box_group.x + box_group.width
    );
    assert!(
        scene.lifelines[1].x - scene.lifelines[0].x >= 96,
        "autonumbered return label '[002] response' should widen column span (got {})",
        scene.lifelines[1].x - scene.lifelines[0].x
    );
}

#[test]
fn interior_virtual_endpoints_clear_neighbor_lifelines() {
    let src = "@startuml\n\
participant A\n\
participant B\n\
A -> [*] : out\n\
[*] -> B : in\n\
@enduml\n";
    let scene = layout_src(src, LayoutOptions::default());
    let a_cx = scene.lifelines[0].x;
    let b_cx = scene.lifelines[1].x;
    assert!(
        scene.messages[0].x2 < b_cx,
        "A -> [*] endpoint ({}) must stay clear left of B's lifeline ({b_cx})",
        scene.messages[0].x2
    );
    assert!(
        scene.messages[1].x1 > a_cx,
        "[*] -> B endpoint ({}) must stay clear right of A's lifeline ({a_cx})",
        scene.messages[1].x1
    );
}

#[test]
fn overflow_and_negative_controls_stay_valid_and_bounded() {
    for rel in [
        "tests/fixtures/overflow/overflow_dense_participant_headers.puml",
        "tests/fixtures/overflow/overflow_message_labels.puml",
        "tests/fixtures/overflow/overflow_multiline_group_ref_note_combo.puml",
        "tests/fixtures/overflow/overflow_note_ref_advanced_forms_nonoverlap.puml",
        "tests/fixtures/overflow/overflow_notes_refs_groups.puml",
    ] {
        let svg = puml::render_source_to_svg(&repo_file(rel))
            .unwrap_or_else(|e| panic!("overflow fixture {rel} failed to render: {e:?}"));
        let (w, h) = svg_viewbox(&svg);
        assert!(w > 0 && h > 0, "{rel}: non-positive viewBox {w}x{h}");
        let doc = roxmltree::Document::parse(&svg).expect("valid SVG");
        for node in doc.descendants().filter(|n| n.has_tag_name("rect")) {
            if let Some(x) = node.attribute("x").and_then(|v| v.parse::<i32>().ok()) {
                assert!(x >= 0, "{rel}: negative rect x={x}");
            }
            if let Some(y) = node.attribute("y").and_then(|v| v.parse::<i32>().ok()) {
                assert!(y >= 0, "{rel}: negative rect y={y}");
            }
        }
    }

    for neg in [
        "tests/fixtures/errors/invalid_unclosed.puml",
        "tests/fixtures/lifecycle/invalid_return_without_caller_context.puml",
    ] {
        assert!(
            puml::render_source_to_svg(&repo_file(neg)).is_err(),
            "negative control {neg} must still fail cleanly"
        );
    }
}

/// Extract `(top_y, bottom_y)` for each filled note `<path>` or `<polygon>` in a
/// rendered sequence SVG.
fn svg_note_vertical_spans(svg: &str) -> Vec<(i32, i32)> {
    let doc = roxmltree::Document::parse(svg).expect("valid SVG");
    let mut spans = Vec::new();
    for node in doc.descendants() {
        let fill = node.attribute("fill").unwrap_or("");
        if fill != "#fff8c4" {
            continue;
        }
        if node.has_tag_name("path") {
            let d = node.attribute("d").expect("note path has d attribute");
            let mut top_y = None;
            let mut bottom_y = None;
            for token in d.split_whitespace() {
                if let Some(coords) = token.strip_prefix('M') {
                    if let Some((_, y_str)) = coords.split_once(',') {
                        top_y = y_str.parse::<i32>().ok();
                    }
                } else if let Some(y_str) = token.strip_prefix('V') {
                    bottom_y = y_str.parse::<i32>().ok();
                }
            }
            spans.push((
                top_y.expect("folded note path M top y"),
                bottom_y.expect("folded note path V bottom y"),
            ));
        } else if node.has_tag_name("polygon") {
            let pts = node
                .attribute("points")
                .expect("hexagonal note polygon has points");
            let ys: Vec<i32> = pts
                .split_whitespace()
                .filter_map(|pair| pair.split_once(','))
                .map(|(_, y)| y.parse::<i32>().expect("integer polygon y"))
                .collect();
            let top_y = *ys.iter().min().expect("non-empty polygon");
            let bottom_y = *ys.iter().max().expect("non-empty polygon");
            spans.push((top_y, bottom_y));
        }
    }
    spans
}

/// Find the `y` baseline of the first `<text>` element whose text matches `label`.
fn svg_text_baseline_y(svg: &str, label: &str) -> i32 {
    let doc = roxmltree::Document::parse(svg).expect("valid SVG");
    doc.descendants()
        .find(|n| n.has_tag_name("text") && n.text() == Some(label))
        .and_then(|n| n.attribute("y"))
        .and_then(|y| y.parse::<i32>().ok())
        .unwrap_or_else(|| panic!("expected <text> with exact content '{label}'"))
}

#[test]
fn notes_clear_subsequent_message_labels_and_footboxes() {
    let src = repo_file("docs/examples/sequence/07_notes.puml");
    let svg = puml::render_source_to_svg(&src).expect("07_notes.puml renders");
    let scene = layout_src(&src, LayoutOptions::default());

    let note_spans = svg_note_vertical_spans(&svg);
    assert_eq!(note_spans.len(), 3, "07_notes.puml has 3 note boxes");

    let delegate_y = svg_text_baseline_y(&svg, "delegate");
    let response_y = svg_text_baseline_y(&svg, "response");
    let reply_y = svg_text_baseline_y(&svg, "reply");

    // Note 0 ("server routing") must sit strictly above "delegate" label (font-size 12).
    assert!(
        note_spans[0].1 <= delegate_y - 12,
        "server routing note bottom ({}) must be <= delegate baseline - 12 ({})",
        note_spans[0].1,
        delegate_y - 12
    );
    // Note 1 ("internal exchange") must sit strictly above "response" and "reply" labels.
    assert!(
        note_spans[1].1 <= response_y - 12,
        "internal exchange note bottom ({}) must be <= response baseline - 12 ({})",
        note_spans[1].1,
        response_y - 12
    );
    assert!(
        note_spans[1].1 <= reply_y - 12,
        "internal exchange note bottom ({}) must be <= reply baseline - 12 ({})",
        note_spans[1].1,
        reply_y - 12
    );
    // Note 2 ("client received", last event) must sit strictly above footboxes.
    let footbox_top = scene
        .footboxes
        .iter()
        .map(|f| f.y)
        .min()
        .expect("footboxes visible");
    assert!(
        note_spans[2].1 <= footbox_top - 12,
        "last note bottom ({}) must clear footbox top ({footbox_top})",
        note_spans[2].1
    );

    // Verify the same invariant across complex real-world fixtures with notes before messages.
    for (rel, next_label) in [
        (
            "docs/examples/sequence/48_complex_ref_over_multibox.puml",
            "[03] GET user:profile:{uid}",
        ),
        ("docs/diagrams/pipeline-sequence.puml", "raw source"),
        ("docs/examples/groups_notes.puml", "400 Bad"),
    ] {
        let fixture_svg =
            puml::render_source_to_svg(&repo_file(rel)).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
        let spans = svg_note_vertical_spans(&fixture_svg);
        assert!(!spans.is_empty(), "{rel} should contain at least one note");
        let label_y = svg_text_baseline_y(&fixture_svg, next_label);
        assert!(
            spans[0].1 <= label_y - 12,
            "{rel}: note bottom ({}) must be <= '{next_label}' baseline - 12 ({})",
            spans[0].1,
            label_y - 12
        );
    }

    // Aligned `/ note` boxes share the exact same y, and a taller aligned note
    // must still push the next message's label clear of its bottom border.
    let aligned_src = "@startuml\n\
Alice -> Bob: start\n\
note left of Alice\n\
  short\n\
end note\n\
/ note right of Bob\n\
  taller line 1\n\
  taller line 2\n\
  taller line 3\n\
end note\n\
Bob -> Alice: after aligned\n\
@enduml\n";
    let aligned_scene = layout_src(aligned_src, LayoutOptions::default());
    assert_eq!(aligned_scene.notes.len(), 2);
    assert_eq!(
        aligned_scene.notes[0].y, aligned_scene.notes[1].y,
        "aligned note must share exact y with preceding note"
    );
    let aligned_svg = puml::render_source_to_svg(aligned_src).expect("aligned notes render");
    let aligned_spans = svg_note_vertical_spans(&aligned_svg);
    // "after aligned" wraps onto two lines on compact Alice..Bob columns; check
    // the top line ("after") so even multiline wrapped labels clear the note.
    let after_y = svg_text_baseline_y(&aligned_svg, "after");
    let max_note_bottom = aligned_spans.iter().map(|(_, b)| *b).max().unwrap();
    assert!(
        max_note_bottom <= after_y - 12,
        "taller aligned note bottom ({max_note_bottom}) must be <= next label baseline - 12 ({})",
        after_y - 12
    );
}

#[test]
fn actor_and_queue_boxes_clear_icons_at_monospace_font_size_13() {
    // Monospace font-size="13" renders at ~7.8–8.0px/char in browsers/resvg.
    const MONO_13_CHAR_PX: i32 = 8;

    let participants_scene = layout_src(
        &repo_file("docs/examples/sequence/02_participants.puml"),
        LayoutOptions::default(),
    );
    let user = participants_scene
        .participants
        .iter()
        .find(|p| p.id == "User")
        .expect("Actor User in 02_participants.puml");
    let user_cx = user.x + (user.width / 2);
    let user_arm_right = user.x + 22;
    let user_half_text = (4 * MONO_13_CHAR_PX) / 2;
    assert!(
        user_cx - user_half_text > user_arm_right,
        "Actor 'User' (x={}, width={}, cx={user_cx}) text left ({}) must clear stick-figure arm ({user_arm_right})",
        user.x,
        user.width,
        user_cx - user_half_text
    );

    let large_scene = layout_src(
        &repo_file("docs/examples/sequence/15_large_diagram.puml"),
        LayoutOptions::default(),
    );
    let mail = large_scene
        .participants
        .iter()
        .find(|p| p.id == "Mail")
        .expect("Queue Email Queue (Mail) in 15_large_diagram.puml");
    let mail_cx = mail.x + (mail.width / 2);
    let max_chars = mail
        .display_lines
        .iter()
        .map(|l| l.chars().count() as i32)
        .max()
        .unwrap_or(0);
    let mail_half_text = (max_chars * MONO_13_CHAR_PX + 1) / 2;
    let left_ellipse_inner = mail.x + 16;
    let right_ellipse_inner = mail.x + mail.width - 16;
    assert!(
        mail_cx - mail_half_text > left_ellipse_inner,
        "Queue 'Email\\nQueue' (x={}, width={}, cx={mail_cx}) text left ({}) must clear left ellipse ({left_ellipse_inner})",
        mail.x,
        mail.width,
        mail_cx - mail_half_text
    );
    assert!(
        mail_cx + mail_half_text < right_ellipse_inner,
        "Queue 'Email\\nQueue' (x={}, width={}, cx={mail_cx}) text right ({}) must clear right ellipse ({right_ellipse_inner})",
        mail.x,
        mail.width,
        mail_cx + mail_half_text
    );
}

#[test]
fn participant_only_promoted_targets_preserve_exact_dimensions() {
    let hello_svg = puml::render_source_to_svg(&repo_file("tests/fixtures/basic/hello.puml"))
        .expect("hello.puml renders");
    let basic_svg = puml::render_source_to_svg(&repo_file("docs/examples/sequence/01_basic.puml"))
        .expect("01_basic.puml renders");
    assert_eq!(svg_viewbox(&hello_svg), (121, 156));
    assert_eq!(svg_viewbox(&basic_svg), (136, 156));
}
