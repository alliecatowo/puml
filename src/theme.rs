mod catalog;
pub mod color;

mod apply;
mod cascade;
mod effective;
mod presets;
mod sequence_palette;
pub mod shared_cascade;
mod skinparam;
pub mod style_builder;
mod styles;
mod values;

pub use apply::*;
pub use cascade::*;
pub use catalog::LOCAL_SEQUENCE_THEME_CATALOG;
pub use color::css3_color_to_hex;
pub use effective::*;
pub use presets::*;
pub use shared_cascade::families::{
    activity_node_effective_style, mindmap_node_effective_style,
    sequence_participant_effective_style, sequence_participant_effective_style_with_stereotype,
    state_node_effective_style, timing_lane_effective_style, EffectiveActivityNodeStyle,
    EffectiveMindMapNodeStyle, EffectiveSequenceParticipantStyle, EffectiveStateNodeStyle,
    EffectiveTimingLaneStyle,
};
pub use shared_cascade::{resolve_color, CascadeInput, CascadeTier};
pub use skinparam::*;
pub use style_builder::{EffectiveStyle, StyleBuilder, StyleQuery};
pub use styles::*;
pub use values::*;
