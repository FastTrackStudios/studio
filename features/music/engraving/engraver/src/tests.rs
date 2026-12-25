mod chart_paint_bench;
mod chart_theme;
mod chordsheet_engraving;
#[path = "tests/030_compound_meter.rs"]
mod compound_meter;
mod cue_layout;
mod element_highlight;
mod engraving_pictures;
#[path = "tests/028_feature_showcase.rs"]
mod feature_showcase;
mod glyph_fallback;
#[cfg(feature = "paint")]
mod golden;
mod header_only_charts;
#[path = "tests/020_horizontal_spacing_diagnostic.rs"]
mod horizontal_spacing_diagnostic;
mod input_bars;
mod long_chart_bench;
mod lyric_lane_pdf;
#[path = "tests/019_measure_width_consistency.rs"]
mod measure_width_consistency;
#[path = "tests/029_melody_pitch.rs"]
mod melody_pitch;
mod one_pipeline;
mod playback_cursor;
mod push_action;
mod push_chords;
mod rhythm_chart_layout;
mod stays_whole;
#[path = "tests/027_stop_signs.rs"]
mod stop_signs;
#[path = "tests/018_visual_rhythm.rs"]
mod visual_rhythm;
mod voices;
