use super::super::svg::creole_text;
use crate::scene::{Scene, StructureKind};

pub(super) fn render_sequence_structures(out: &mut String, scene: &Scene) {
    let plantuml = scene.style.plantuml_palette_active();
    for s in &scene.structures {
        match s.kind {
            StructureKind::Delay => {
                let stroke = if plantuml { "#181818" } else { "#777" };
                let (text_attrs, text_color) = if plantuml {
                    (
                        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" fill=\"#000000\"",
                        "#000000",
                    )
                } else {
                    (
                        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" fill=\"#444\"",
                        "#444",
                    )
                };
                out.push_str(&format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\" stroke-dasharray=\"3 7\"/>",
                    s.x1, s.y, s.x2, s.y, stroke
                ));
                if let Some(label) = &s.label {
                    out.push_str(&creole_text(
                        (s.x1 + s.x2) / 2,
                        s.y - 6,
                        text_attrs,
                        label,
                        text_color,
                    ));
                }
            }
            StructureKind::Divider => {
                let stroke = if plantuml { "#181818" } else { "#666" };
                let (text_attrs, text_color) = if plantuml {
                    (
                        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" fill=\"#000000\"",
                        "#000000",
                    )
                } else {
                    (
                        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" fill=\"#333\"",
                        "#333",
                    )
                };
                out.push_str(&format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\" stroke-dasharray=\"8 5\"/>",
                    s.x1, s.y, s.x2, s.y, stroke
                ));
                if let Some(label) = &s.label {
                    out.push_str(&creole_text(
                        (s.x1 + s.x2) / 2,
                        s.y - 6,
                        text_attrs,
                        label,
                        text_color,
                    ));
                }
            }
            StructureKind::Separator => {
                let stroke = if plantuml { "#181818" } else { "#222" };
                let (text_attrs, text_color) = if plantuml {
                    (
                        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" font-weight=\"600\" fill=\"#000000\"",
                        "#000000",
                    )
                } else {
                    (
                        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" font-weight=\"600\" fill=\"#222\"",
                        "#222",
                    )
                };
                out.push_str(&format!(
                    "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
                    s.x1, s.y, s.x2, s.y, stroke
                ));
                let label = if let Some(label) = &s.label {
                    format!("== {} ==", label)
                } else {
                    "== ==".to_string()
                };
                out.push_str(&creole_text(
                    (s.x1 + s.x2) / 2,
                    s.y - 6,
                    text_attrs,
                    &label,
                    text_color,
                ));
            }
            StructureKind::Spacer => {}
        }
    }
}
