//! Chart module - Chart data types and structures

#[allow(clippy::module_inception)]
pub mod chart;
pub mod commands;
pub mod cues;
pub mod display;
pub mod dynamics;
pub mod feel;
pub mod fold;
pub mod index;
pub mod measure;
pub mod melody;
pub mod memory;
pub mod notations;
pub mod pace;
pub mod position;
pub mod rhythm;
pub mod road_signs;
pub mod semantic_role;
pub mod settings;
pub mod source_link;
pub mod templates;
pub mod track;
pub mod types;

// Lyric and chord-syllable alignment modules
pub mod chord_syllable_alignment;
pub mod lyric_chord_parser;
pub mod lyrics;
pub mod syllable_parser;

pub use chart::{Chart, ChartClef};
pub use commands::Command;
pub use cues::{InstrumentGroup, TextCue};
pub use dynamics::DynamicMarking;
pub use feel::Feel;
pub use fold::{expand_repeats, fold_sections, fold_similes, unfold_sections, unfold_similes};
pub use index::{ChartIndex, ElementId};
pub use measure::{KeyChange, Measure, RhythmSlash, TempoChange, TimeSignatureChange};
pub use melody::{Melody, MelodyNote, MelodyVariables, OctaveModifier};
pub use memory::ChordMemory;
pub use notations::{
    BarlineStyle, Dynamic, DynamicLevel, FiguredBass, FiguredBassRow, Hairpin, HairpinKind, Placement, RepeatMark, StaffText,
    SuspensionFigure, Volta,
};
pub use pace::{GradualKind, GradualTempo, Pace, TempoStretch, bar_tempos};
pub use position::ChartPosition;
pub use rhythm::{BeatStructure, ResolvedRhythm, SectionRhythms, Spillback};
pub use road_signs::{RoadSign, Until};
pub use semantic_role::{NavigationType, SemanticRole};
pub use settings::{ChartSetting, ChartSettings, ChartSettingsCheckpoint, RepeatChordSymbols, SettingValue};
pub use source_link::SourceLink;
pub use templates::TemplateManager;
pub use track::{Track, TrackType};
pub use types::{ChartSection, ChordInstance, LayoutBreak, Measure as TypesMeasure, RestRun};

// Lyric and chord-syllable alignment re-exports
pub use self::lyrics::{ChordAttachment, LyricLine, LyricSegment, LyricSourceFormat, LyricSyllable, LyricSyncLevel};
pub use chord_syllable_alignment::{ChordAttachmentType, ChordSyllableAligner, ChordSyllableMapping, SectionAlignment};
pub use lyric_chord_parser::LyricChordParser;
pub use syllable_parser::SyllableParser;
