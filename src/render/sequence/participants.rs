use super::super::svg::{creole_text, render_actor_stick_figure};
use super::messages::normalize_message_color;
use crate::model::ParticipantRole;
use crate::scene::{GroupBox, ParticipantBox, Scene};

pub(super) fn render_participant_group_box(out: &mut String, group: &GroupBox, scene: &Scene) {
    let default_fill = if scene
        .style
        .uses_plantuml_default(scene.style.sources.group_background_color)
    {
        "#dddddd"
    } else {
        scene.style.group_background_color.as_str()
    };
    let fill = group
        .color
        .as_deref()
        .and_then(normalize_message_color)
        .unwrap_or(default_fill);
    out.push_str(&format!(
        "<rect class=\"sequence-participant-group\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
        group.x,
        group.y,
        group.width,
        group.height,
        fill,
        scene.style.group_border_color
    ));
    if let Some(label) = &group.label {
        let (attrs, color) = if scene.style.plantuml_palette_active() {
            (
                "font-family=\"monospace\" font-size=\"12\" font-weight=\"600\" fill=\"#000000\"",
                "#000000",
            )
        } else {
            (
                "font-family=\"monospace\" font-size=\"12\" font-weight=\"600\"",
                "#333",
            )
        };
        out.push_str(&creole_text(group.x + 8, group.y + 16, attrs, label, color));
    }
}

fn role_colors<'a>(
    scene: &'a Scene,
    puml_fill: &'a str,
    puml_stroke: &'a str,
) -> (&'a str, &'a str) {
    if scene.style.plantuml_palette_active() {
        (
            scene.style.participant_background_color.as_str(),
            scene.style.participant_border_color.as_str(),
        )
    } else {
        (puml_fill, puml_stroke)
    }
}

pub(super) fn render_participant_box(
    out: &mut String,
    participant: &ParticipantBox,
    scene: &Scene,
) {
    let x = participant.x;
    let y = participant.y;
    let width = participant.width;
    let height = participant.height;
    let display_lines = &participant.display_lines;
    let cx = x + (width / 2);

    match participant.role {
        ParticipantRole::Participant => {
            let rx = scene.style.round_corner;
            let shadow_attr = if scene.style.shadowing {
                " filter=\"url(#shadow)\""
            } else {
                ""
            };
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" ry=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"{shadow_attr}/>",
                x,
                y,
                width,
                height,
                rx,
                rx,
                scene.style.participant_background_color,
                scene.style.participant_border_color,
                shadow_attr = shadow_attr
            ));
        }
        ParticipantRole::Actor => {
            // Canonical actor stick-figure (issue #715). The rounded rect provides the
            // coloured background; the canonical helper renders the figure centred in the
            // left icon area (cx = x+12) with cy = y+16 so proportions match family.rs.
            let (fill, stroke) = role_colors(scene, "#fff3e0", "#8a5a00");
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"8\" ry=\"8\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x, y, width, height, fill, stroke
            ));
            render_actor_stick_figure(out, x + 12, y + 16, stroke);
        }
        ParticipantRole::Boundary => {
            let (fill, stroke) = role_colors(scene, "#eef8ff", "#1b5e8a");
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\" stroke-dasharray=\"5 3\"/>",
                x, y, width, height, fill, stroke
            ));
            out.push_str(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 6,
                y + 4,
                x + 6,
                y + height - 4,
                stroke
            ));
            out.push_str(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + width - 6,
                y + 4,
                x + width - 6,
                y + height - 4,
                stroke
            ));
        }
        ParticipantRole::Control => {
            let (fill, stroke) = role_colors(scene, "#edf7ed", "#2d6a2d");
            out.push_str(&format!(
                "<polygon points=\"{},{} {},{} {},{} {},{} {},{} {},{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 10,
                y,
                x + width - 10,
                y,
                x + width,
                y + height / 2,
                x + width - 10,
                y + height,
                x + 10,
                y + height,
                x,
                y + height / 2,
                fill,
                stroke
            ));
            out.push_str(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 10,
                y + height / 2,
                x + width - 10,
                y + height / 2,
                stroke
            ));
        }
        ParticipantRole::Entity => {
            let (fill, stroke) = role_colors(scene, "#f4f0ff", "#4e3a8f");
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" ry=\"3\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x, y, width, height, fill, stroke
            ));
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" ry=\"2\" fill=\"none\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 4,
                y + 4,
                width - 8,
                height - 8,
                stroke
            ));
            out.push_str(&format!(
                "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 6,
                y + 12,
                x + width - 6,
                y + 12,
                stroke
            ));
        }
        ParticipantRole::Database => {
            let (fill, stroke) = role_colors(scene, "#e9f5ff", "#1b5e8a");
            out.push_str(&format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                cx,
                y + 6,
                (width / 2) - 2,
                fill,
                stroke
            ));
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 2,
                y + 6,
                width - 4,
                height - 12,
                fill,
                stroke
            ));
            out.push_str(&format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"{}\" ry=\"6\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                cx,
                y + height - 6,
                (width / 2) - 2,
                fill,
                stroke
            ));
        }
        ParticipantRole::Collections => {
            let (fill, stroke) = role_colors(scene, "#fff9e8", "#8a6d1b");
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"3\" ry=\"3\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x, y + 4, width, height - 4, fill, stroke
            ));
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" ry=\"2\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 8, y, 24, 8, fill, stroke
            ));
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"2\" ry=\"2\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 14, y + 2, 24, 8, fill, stroke
            ));
        }
        ParticipantRole::Queue => {
            // Render queue as a horizontal cylinder (pipe) icon with neutral blue palette,
            // consistent with other shaped participants (Database, Boundary, etc.).
            // The horizontal stripes suggest a FIFO queue visually.
            let (fill, stroke) = role_colors(scene, "#e9f5ff", "#1b5e8a");
            let cap_fill = if scene.style.plantuml_palette_active() {
                fill
            } else {
                "#d0eaff"
            };
            out.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"4\" ry=\"4\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x, y, width, height, fill, stroke
            ));
            // Left ellipse cap — suggests pipe/cylinder opening
            out.push_str(&format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"6\" ry=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + 10,
                y + height / 2,
                (height / 2) - 4,
                cap_fill,
                stroke
            ));
            // Right ellipse cap — other end of cylinder
            out.push_str(&format!(
                "<ellipse cx=\"{}\" cy=\"{}\" rx=\"6\" ry=\"{}\" fill=\"{}\" stroke=\"{}\" stroke-width=\"1\"/>",
                x + width - 10,
                y + height / 2,
                (height / 2) - 4,
                cap_fill,
                stroke
            ));
        }
    }

    let participant_font_color = scene.style.participant_font_color_resolved();
    let text_attrs = scene.style.text_attrs_for_color(
        "text-anchor=\"middle\" font-family=\"monospace\" font-size=\"13\"",
        participant_font_color,
    );
    for (idx, line) in display_lines.iter().enumerate() {
        out.push_str(&creole_text(
            cx,
            y + 21 + (idx as i32 * 16),
            &text_attrs,
            line,
            participant_font_color,
        ));
    }
}
