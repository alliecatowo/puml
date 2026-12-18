use std::collections::{BTreeMap, BTreeSet};

use crate::model::{ParticipantRole, SequenceEventKind, SequencePage, VirtualEndpointSide};
use crate::scene::{LayoutOptions, ParticipantBox};

use super::autonumber::AutonumberState;
use super::text::{normalize_label_lines, visual_char_count};

/// Minimum horizontal gap between adjacent participant header boxes when
/// `skinparam participantPadding` is not explicitly set.
const MIN_PARTICIPANT_BOX_GAP: i32 = 16;

/// Clearance required to the right of a participant with a self-loop message
/// so the 44px loop U-turn never touches the next participant's lifeline.
const SELF_LOOP_NEIGHBOR_CLEARANCE: i32 = 56;

/// Clearance required between adjacent lifelines when an interior participant
/// emits or receives a virtual endpoint (offset 56px) toward its neighbor.
const VIRTUAL_ENDPOINT_NEIGHBOR_CLEARANCE: i32 = 72;

/// Upper bound on user-configured `participantPadding` / `boxPadding` values
/// to prevent `i32` overflow on adversarial inputs.
const MAX_CONFIGURED_PADDING: i32 = 2000;

/// Horizontal padding added around the widest line of a message label when
/// sizing the lifeline span between its endpoints (left inset + arrowhead room).
const MESSAGE_LABEL_SPAN_PADDING: i32 = 20;

/// Per-character pixel estimate matching `text::message_label_lines` and
/// `default_monospace_width` (7px/char).
const CHAR_WIDTH_PX: i32 = 7;

/// Rounded-up monospace advance at `font-size="13"` (~7.8px/char in browsers).
/// Participant labels use this font size regardless of the participant shape.
const MONO_13_CHAR_PX: i32 = 8;

pub(super) struct ParticipantColumns {
    pub(super) participants: Vec<ParticipantBox>,
    pub(super) centers_by_id: BTreeMap<String, i32>,
    pub(super) bounds_by_id: BTreeMap<String, (i32, i32)>,
    pub(super) max_participant_right: i32,
    pub(super) participant_height: i32,
    pub(super) created_display_lines: BTreeMap<String, (Vec<String>, ParticipantRole)>,
}

/// Role-aware `(min_width, horizontal_padding, char_px)` so shaped participant
/// icons (stick figure, queue end-caps, hexagon bevels, vertical rails, stacked
/// collection tabs) retain `>= 4px` separation from centered label text. Plain
/// participants keep their compact sizing whenever the label already fits.
fn role_width_metrics(role: ParticipantRole) -> (i32, i32, i32) {
    match role {
        ParticipantRole::Participant => (40, 14, CHAR_WIDTH_PX),
        ParticipantRole::Actor => (64, 52, MONO_13_CHAR_PX),
        ParticipantRole::Queue => (64, 40, MONO_13_CHAR_PX),
        ParticipantRole::Control => (52, 28, MONO_13_CHAR_PX),
        ParticipantRole::Boundary => (48, 22, MONO_13_CHAR_PX),
        ParticipantRole::Collections => (52, 16, MONO_13_CHAR_PX),
        ParticipantRole::Entity | ParticipantRole::Database => (44, 18, MONO_13_CHAR_PX),
    }
}

fn content_participant_width(
    lines: &[String],
    role: ParticipantRole,
    participant_max_chars: usize,
    options: &LayoutOptions,
) -> i32 {
    let (role_min, role_pad, char_px) = role_width_metrics(role);
    let max_line_chars = lines
        .iter()
        .map(|line| visual_char_count(line))
        .max()
        .unwrap_or(0);
    let max_line_chars = i32::try_from(max_line_chars).unwrap_or(i32::MAX);
    let max_line_px = max_line_chars.saturating_mul(char_px);
    let base_max_width = options.participant_width.max(1);
    let max_width = if role == ParticipantRole::Participant {
        base_max_width
    } else {
        let text_budget = (participant_max_chars as i32)
            .saturating_mul(char_px)
            .max(base_max_width.saturating_sub(14));
        text_budget.saturating_add(role_pad)
    };
    let min_width = role_min.min(max_width);
    let width = max_line_px
        .saturating_add(role_pad)
        .clamp(min_width, max_width);
    if role == ParticipantRole::Participant {
        // Wrapping keeps ordinary words atomic. If such a label is wider than
        // the preferred box, grow only enough to fit the rendered line.
        width.max(max_line_chars.saturating_mul(MONO_13_CHAR_PX))
    } else {
        width
    }
}

fn label_max_line_px(label: &str) -> i32 {
    label
        .lines()
        .map(|line| visual_char_count(line) as i32 * CHAR_WIDTH_PX)
        .max()
        .unwrap_or(0)
}

/// Count how many `box` participant-group boundaries are crossed between two
/// adjacent participants so neighboring boxes do not visually collide.
fn group_boundary_edges(document: &SequencePage, left_id: &str, right_id: &str) -> i32 {
    let mut edges = 0_i32;
    for group in &document.participant_groups {
        let left_in = group.participant_ids.iter().any(|id| id == left_id);
        let right_in = group.participant_ids.iter().any(|id| id == right_id);
        if left_in != right_in {
            edges += 1;
        }
    }
    edges
}

/// Compute content-driven participant box widths and message-aware column
/// center spacing. The configured participant width still sets the wrapping
/// budget. A plain header can grow to fit an intact word that exceeds it.
pub(super) fn compute_participant_columns(
    document: &SequencePage,
    options: &LayoutOptions,
) -> ParticipantColumns {
    let participant_text_max_width = options.participant_width.saturating_sub(16).max(8);
    let participant_max_chars = (participant_text_max_width / CHAR_WIDTH_PX).max(1) as usize;

    let mut lines_per_participant = Vec::with_capacity(document.participants.len());
    let mut widths = Vec::with_capacity(document.participants.len());
    let mut index_by_id = BTreeMap::new();
    let mut max_participant_line_count = 1_i32;

    for (idx, participant) in document.participants.iter().enumerate() {
        let lines = normalize_label_lines(
            &participant.display,
            participant_max_chars,
            options.text_overflow_policy,
        );
        max_participant_line_count = max_participant_line_count.max(lines.len() as i32);
        widths.push(content_participant_width(
            &lines,
            participant.role,
            participant_max_chars,
            options,
        ));
        index_by_id.insert(participant.id.clone(), idx);
        lines_per_participant.push(lines);
    }

    let participant_height =
        ((max_participant_line_count * 16) + 12).max(options.participant_height);
    let count = document.participants.len();
    let mut gaps = vec![0_i32; count.saturating_sub(1)];

    let min_box_gap = document
        .style
        .participant_padding
        .map(|padding| padding.clamp(4, MAX_CONFIGURED_PADDING))
        .unwrap_or(MIN_PARTICIPANT_BOX_GAP);
    let box_padding = document
        .style
        .box_padding
        .unwrap_or(12)
        .clamp(0, MAX_CONFIGURED_PADDING);

    for i in 0..gaps.len() {
        let right_half = widths[i] - (widths[i] / 2);
        let left_half = widths[i + 1] / 2;
        let boundary_edges = group_boundary_edges(
            document,
            &document.participants[i].id,
            &document.participants[i + 1].id,
        );
        gaps[i] = right_half
            .saturating_add(min_box_gap)
            .saturating_add(boundary_edges.saturating_mul(box_padding))
            .saturating_add(left_half);
    }

    // Dry-run autonumber alongside messages/returns so message-driven column
    // gaps fit labels up to `hops * options.participant_spacing` while keeping
    // overflow labels wrapped identically to the per-hop cap.
    let mut self_loop_indices = BTreeSet::new();
    let mut autonumber = AutonumberState::default();
    for event in &document.events {
        match &event.kind {
            SequenceEventKind::Autonumber(spec) => autonumber.update(spec.as_deref()),
            SequenceEventKind::Message {
                from,
                to,
                from_virtual,
                to_virtual,
                label,
                ..
            } => {
                let effective_label = autonumber.apply(label.clone());
                if let Some(meta) = from_virtual {
                    if let Some(&to_idx) = index_by_id.get(to) {
                        reserve_virtual_clearance(&mut gaps, to_idx, meta.side);
                    }
                    continue;
                }
                if let Some(meta) = to_virtual {
                    if let Some(&from_idx) = index_by_id.get(from) {
                        reserve_virtual_clearance(&mut gaps, from_idx, meta.side);
                    }
                    continue;
                }
                let (Some(&from_idx), Some(&to_idx)) = (index_by_id.get(from), index_by_id.get(to))
                else {
                    continue;
                };
                if from_idx == to_idx {
                    self_loop_indices.insert(from_idx);
                    continue;
                }
                if let Some(text) = effective_label.as_deref() {
                    widen_span_for_label(&mut gaps, from_idx, to_idx, text, options);
                }
            }
            SequenceEventKind::Return { from, to, label } => {
                let (Some(from_id), Some(to_id)) = (from.as_deref(), to.as_deref()) else {
                    continue;
                };
                let effective_label = autonumber.apply(label.clone());
                let (Some(&from_idx), Some(&to_idx)) =
                    (index_by_id.get(from_id), index_by_id.get(to_id))
                else {
                    continue;
                };
                if from_idx == to_idx {
                    self_loop_indices.insert(from_idx);
                    continue;
                }
                if let Some(text) = effective_label.as_deref() {
                    widen_span_for_label(&mut gaps, from_idx, to_idx, text, options);
                }
            }
            _ => {}
        }
    }

    for idx in self_loop_indices {
        if idx < gaps.len() {
            gaps[idx] = gaps[idx].max(SELF_LOOP_NEIGHBOR_CLEARANCE);
        }
    }

    widen_gaps_for_wide_box_titles(
        document,
        &index_by_id,
        &widths,
        &mut gaps,
        box_padding,
        min_box_gap,
    );

    let mut participants = Vec::with_capacity(count);
    let mut centers_by_id = BTreeMap::new();
    let mut bounds_by_id = BTreeMap::new();
    let mut created_display_lines = BTreeMap::new();
    let mut max_participant_right = options.margin;

    let mut current_center = 0_i32;
    for (idx, (participant, lines)) in document
        .participants
        .iter()
        .zip(lines_per_participant)
        .enumerate()
    {
        let width = widths[idx];
        let center_x = if idx == 0 {
            options.margin.saturating_add(width / 2)
        } else {
            current_center.saturating_add(gaps[idx - 1])
        };
        current_center = center_x;
        let x = center_x.saturating_sub(width / 2);

        max_participant_right = max_participant_right.max(x + width);
        centers_by_id.insert(participant.id.clone(), center_x);
        bounds_by_id.insert(participant.id.clone(), (x, x + width));

        if document.created_participants.contains(&participant.id) {
            created_display_lines.insert(participant.id.clone(), (lines, participant.role));
            continue;
        }

        participants.push(ParticipantBox {
            id: participant.id.clone(),
            display_lines: lines,
            role: participant.role,
            x,
            y: options.margin,
            width,
            height: participant_height,
        });
    }

    ParticipantColumns {
        participants,
        centers_by_id,
        bounds_by_id,
        max_participant_right,
        participant_height,
        created_display_lines,
    }
}

fn widen_gaps_for_wide_box_titles(
    document: &SequencePage,
    index_by_id: &BTreeMap<String, usize>,
    widths: &[i32],
    gaps: &mut [i32],
    box_padding: i32,
    min_box_gap: i32,
) {
    let mut group_spans: Vec<(usize, usize, Option<&str>)> = document
        .participant_groups
        .iter()
        .filter_map(|group| {
            let mut indices = group
                .participant_ids
                .iter()
                .filter_map(|id| index_by_id.get(id).copied());
            let first = indices.next()?;
            let (first, last) =
                indices.fold((first, first), |(lo, hi), idx| (lo.min(idx), hi.max(idx)));
            Some((first, last, group.label.as_deref()))
        })
        .collect();
    group_spans.sort_by_key(|&(first, last, _)| (last, first));

    for (first, last, label) in group_spans {
        if last >= gaps.len() {
            continue;
        }
        let inner_span = gaps[first..last]
            .iter()
            .copied()
            .fold(0_i32, i32::saturating_add);
        let member_box_width = (widths[first] / 2)
            .saturating_add(inner_span)
            .saturating_add(widths[last] - (widths[last] / 2))
            .saturating_add(box_padding.saturating_mul(2));
        let (box_title_min_width, _) = super::text::group_content_min_size("box", label);
        if box_title_min_width <= member_box_width {
            continue;
        }
        let box_right_from_last_center = box_title_min_width
            .saturating_sub(box_padding)
            .saturating_sub(widths[first] / 2)
            .saturating_sub(inner_span);
        let last_id = &document.participants[last].id;
        let next_id = &document.participants[last + 1].id;
        let next_box_edges = document
            .participant_groups
            .iter()
            .filter(|group| {
                !group.participant_ids.iter().any(|id| id == last_id)
                    && group.participant_ids.iter().any(|id| id == next_id)
            })
            .count() as i32;
        let needed_gap = box_right_from_last_center
            .saturating_add(min_box_gap)
            .saturating_add(next_box_edges.saturating_mul(box_padding))
            .saturating_add(widths[last + 1] / 2);
        gaps[last] = gaps[last].max(needed_gap);
    }
}

fn reserve_virtual_clearance(gaps: &mut [i32], participant_idx: usize, side: VirtualEndpointSide) {
    match side {
        VirtualEndpointSide::Left => {
            if let Some(left_gap_idx) = participant_idx.checked_sub(1) {
                if let Some(gap) = gaps.get_mut(left_gap_idx) {
                    *gap = (*gap).max(VIRTUAL_ENDPOINT_NEIGHBOR_CLEARANCE);
                }
            }
        }
        VirtualEndpointSide::Right => {
            if let Some(gap) = gaps.get_mut(participant_idx) {
                *gap = (*gap).max(VIRTUAL_ENDPOINT_NEIGHBOR_CLEARANCE);
            }
        }
    }
}

fn widen_span_for_label(
    gaps: &mut [i32],
    from_idx: usize,
    to_idx: usize,
    label: &str,
    options: &LayoutOptions,
) {
    let lo = from_idx.min(to_idx);
    let hi = from_idx.max(to_idx);
    let hops = (hi - lo) as i32;
    if hops <= 0 {
        return;
    }
    let label_px = label_max_line_px(label);
    let max_span = hops.saturating_mul(options.participant_spacing.max(1));
    let needed = label_px
        .saturating_add(MESSAGE_LABEL_SPAN_PADDING)
        .min(max_span);
    let current = gaps[lo..hi]
        .iter()
        .copied()
        .fold(0_i32, i32::saturating_add);
    if needed <= current {
        return;
    }
    let deficit = needed - current;
    let base_add = deficit / hops;
    let remainder = (deficit % hops) as usize;
    for (offset, gap) in gaps[lo..hi].iter_mut().enumerate() {
        *gap = gap.saturating_add(base_add + i32::from(offset < remainder));
    }
}
