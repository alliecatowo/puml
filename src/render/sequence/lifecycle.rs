use super::super::svg::escape_text;
use crate::scene::{LifecycleMarkerKind, Scene};

pub(super) fn render_lifecycle_markers(out: &mut String, scene: &Scene) {
    let plantuml = scene.style.plantuml_palette_active();
    for marker in &scene.lifecycle_markers {
        match marker.kind {
            LifecycleMarkerKind::Create => {
                let (fill, stroke) = if plantuml {
                    (
                        scene.style.participant_background_color.as_str(),
                        scene.style.participant_border_color.as_str(),
                    )
                } else {
                    ("#dcfce7", "#15803d")
                };
                out.push_str(&format!(
                    "<circle class=\"sequence-create\" data-participant=\"{}\" cx=\"{}\" cy=\"{}\" r=\"5\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1.5\"/>",
                    escape_text(&marker.participant_id),
                    marker.x,
                    marker.y,
                    fill,
                    stroke
                ));
            }
            LifecycleMarkerKind::Destroy => {
                let stroke = if plantuml {
                    // PlantUML draws the destroy cross in its own dark red,
                    // independent of `ArrowColor`.
                    "#a80036"
                } else {
                    "#b91c1c"
                };
                out.push_str(&format!(
                    "<g class=\"sequence-destroy\" data-participant=\"{}\" stroke=\"{}\" stroke-width=\"2\"><line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/><line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"/></g>",
                    escape_text(&marker.participant_id),
                    stroke,
                    marker.x - 6,
                    marker.y - 6,
                    marker.x + 6,
                    marker.y + 6,
                    marker.x - 6,
                    marker.y + 6,
                    marker.x + 6,
                    marker.y - 6
                ));
            }
        }
    }
}
