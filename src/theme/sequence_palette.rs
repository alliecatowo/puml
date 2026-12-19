//! The `--style puml` side of the sequence palette.

use crate::theme::{SequenceStyle, StyleMode, StyleSource};

impl SequenceStyle {
    /// Put PUML's own palette back on the fields that
    /// [`Self::apply_plantuml_style_mode`] filled in (`--style puml`).
    pub fn apply_puml_style_mode(&mut self) {
        if self.plantuml_palette_active() {
            let s = self.sources;
            let puml = Self::default();
            let restore = |source: StyleSource, slot: &mut String, value: String| {
                if source == StyleSource::Default {
                    *slot = value;
                }
            };
            restore(
                s.participant_background_color,
                &mut self.participant_background_color,
                puml.participant_background_color,
            );
            restore(
                s.participant_border_color,
                &mut self.participant_border_color,
                puml.participant_border_color,
            );
            restore(s.arrow_color, &mut self.arrow_color, puml.arrow_color);
            restore(
                s.lifeline_border_color,
                &mut self.lifeline_border_color,
                puml.lifeline_border_color,
            );
            restore(
                s.note_background_color,
                &mut self.note_background_color,
                puml.note_background_color,
            );
            restore(
                s.note_border_color,
                &mut self.note_border_color,
                puml.note_border_color,
            );
            restore(
                s.group_border_color,
                &mut self.group_border_color,
                puml.group_border_color,
            );
        }
        self.style_mode = StyleMode::Puml;
    }
}
