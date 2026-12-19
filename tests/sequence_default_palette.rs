//! Sequence diagrams start from PlantUML's default palette, which the
//! differential oracle compares as an exact set of written colours (#88).

use std::collections::BTreeSet;

use puml::render_source_to_svg;

fn hex_paints(svg: &str) -> BTreeSet<String> {
    ["fill=\"#", "stroke=\"#"]
        .iter()
        .flat_map(|attr| svg.split(attr).skip(1))
        .filter_map(|rest| rest.split('"').next())
        .map(|hex| format!("#{}", hex.to_ascii_lowercase()))
        .collect()
}

fn set(colors: &[&str]) -> BTreeSet<String> {
    colors.iter().map(|c| c.to_string()).collect()
}

#[test]
fn unstyled_sequence_paints_plantuml_default_colors() {
    let svg = render_source_to_svg("@startuml\nAlice -> Bob: hi\nBob --> Alice\n@enduml\n")
        .expect("renders");
    assert_eq!(hex_paints(&svg), set(&["#000000", "#181818", "#e2e2f0"]));
}

#[test]
fn plain_and_none_themes_match_the_unstyled_sequence() {
    let unstyled = render_source_to_svg("@startuml\nAlice -> Bob: hi\n@enduml\n").expect("renders");
    for theme in ["plain", "_none_"] {
        let source = format!("@startuml\n!theme {theme}\nAlice -> Bob: hi\n@enduml\n");
        let svg = render_source_to_svg(&source).expect("renders");
        assert_eq!(hex_paints(&svg), hex_paints(&unstyled), "{theme}");
    }
}

#[test]
fn explicit_participant_skinparams_still_win() {
    let svg = render_source_to_svg(
        "@startuml\nskinparam participantBackgroundColor #102030\nAlice -> Bob: hi\n@enduml\n",
    )
    .expect("renders");
    let paints = hex_paints(&svg);
    assert!(paints.contains("#102030"), "{paints:?}");
    assert!(
        paints.contains("#ffffff"),
        "dark fill needs light text: {paints:?}"
    );
    assert!(!paints.contains("#e2e2f0"), "{paints:?}");
}
