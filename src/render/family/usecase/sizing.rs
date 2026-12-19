use crate::model::{FamilyNode, FamilyNodeKind};
use crate::render::text_metrics::monospace_width;
use crate::theme::ActorStyle;

use super::super::class_members::{is_family_style_member, is_user_stereotype, parse_spot_member};

/// to skip for a `UseCase` / `BusinessUseCase` node.
///
/// Mirrors `render_usecase_node` so sizing and rendering share a single source
/// of truth (scoped aliases encode display text in `members[0]`).
pub(in crate::render::family) fn usecase_display_label_and_skip(
    node: &FamilyNode,
) -> (&str, usize) {
    if node.name.contains("::") {
        let first_member_is_label = node.members.first().is_some_and(|m| {
            let t = m.text.trim();
            !t.is_empty()
                && !t.starts_with("<<")
                && !t.starts_with('+')
                && !t.starts_with('-')
                && !t.starts_with('#')
                && !t.starts_with('~')
                && !t.starts_with('{')
                && !t.starts_with('\x1f')
                && !t.contains(':')
                && !t.contains('(')
        });
        if first_member_is_label {
            return (node.members[0].text.trim(), 1);
        }
        let short = node.name.rsplit("::").next().unwrap_or(&node.name);
        return (short, 0);
    }
    (node.name.as_str(), 0)
}

/// Compute restrained, overflow-free per-node `(width, height)` for a usecase
/// diagram node, ignoring internal style/encoding members (`\x1fstyle:*`,
/// `\x1fuc:*`, scoped display-label slot).
pub(in crate::render::family) fn usecase_node_dimensions(
    node: &FamilyNode,
    actor_style: ActorStyle,
    hide_stereotype: bool,
) -> (i32, i32) {
    match node.kind {
        FamilyNodeKind::UseCase | FamilyNodeKind::BusinessUseCase => {
            let (label, skip) = usecase_display_label_and_skip(node);
            let ext_points: Vec<&str> = node
                .members
                .iter()
                .filter_map(|m| m.text.strip_prefix("\x1fuc:ext-point:"))
                .collect();
            let visible_members = node
                .members
                .iter()
                .skip(skip)
                .filter(|m| {
                    let t = m.text.trim();
                    !t.is_empty()
                        && !is_family_style_member(t)
                        && !t.starts_with("\x1fuc:")
                        && parse_spot_member(t).is_none()
                        && !(hide_stereotype && is_user_stereotype(t))
                })
                .count() as i32;
            let label_w = monospace_width(label, 8);
            let ext_w = ext_points
                .iter()
                .map(|ep| monospace_width(ep, 6) + 28)
                .max()
                .unwrap_or(0);
            let raw_w = (label_w + 44).max(ext_w).clamp(112, 240);
            let w = raw_w + (raw_w % 2);
            let h = if !ext_points.is_empty()
                || node
                    .members
                    .iter()
                    .any(|m| m.text == "\x1fuc:ext-points-header")
            {
                let raw_h = (44 + 14 + ext_points.len() as i32 * 13).max(66);
                raw_h + (raw_h % 2)
            } else if visible_members > 0 {
                let raw_h = 46 + visible_members * 16;
                raw_h + (raw_h % 2)
            } else {
                46
            };
            (w, h)
        }
        FamilyNodeKind::Actor | FamilyNodeKind::BusinessActor | FamilyNodeKind::Person => {
            let visible_members = node
                .members
                .iter()
                .filter(|m| {
                    let t = m.text.trim();
                    !t.is_empty()
                        && !is_family_style_member(t)
                        && parse_spot_member(t).is_none()
                        && !(hide_stereotype && is_user_stereotype(t))
                })
                .count() as i32;
            let label_w = monospace_width(&node.name, 8);
            let raw_w = (label_w + 26).clamp(96, 210);
            let w = raw_w + (raw_w % 2);
            let base_h = if matches!(node.kind, FamilyNodeKind::BusinessActor) {
                72
            } else {
                match actor_style {
                    ActorStyle::Stick => 64,
                    ActorStyle::Awesome | ActorStyle::Hollow => 74,
                }
            };
            (w, base_h + visible_members * 14)
        }
        FamilyNodeKind::Note => {
            let text = node.label.as_deref().unwrap_or(&node.name);
            let max_line = text
                .lines()
                .map(|l| monospace_width(l, 7) + 28)
                .max()
                .unwrap_or(120)
                .clamp(120, 260);
            let lines = text.lines().count().max(1) as i32;
            (max_line + (max_line % 2), lines * 16 + 22)
        }
        _ => (140, 48),
    }
}
