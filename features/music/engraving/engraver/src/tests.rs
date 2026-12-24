#[path = "tests/018_visual_rhythm.rs"]
mod visual_rhythm;
#[path = "tests/019_measure_width_consistency.rs"]
mod measure_width_consistency;
#[path = "tests/020_horizontal_spacing_diagnostic.rs"]
mod horizontal_spacing_diagnostic;
#[path = "tests/027_stop_signs.rs"]
mod stop_signs;
#[path = "tests/028_feature_showcase.rs"]
mod feature_showcase;
#[path = "tests/029_melody_pitch.rs"]
mod melody_pitch;
#[path = "tests/030_compound_meter.rs"]
mod compound_meter;
mod chart_paint_bench;
mod kept_lines;
mod long_chart_bench;
mod chart_theme;
mod chordsheet_engraving;
mod cue_layout;
mod element_highlight;
mod engraving_pictures;
mod glyph_fallback;
#[cfg(feature = "paint")]
mod golden;
mod header_only_charts;
mod input_bars;
mod lyric_lane_pdf;
mod one_pipeline;
mod playback_cursor;
mod push_action;
mod push_chords;
mod rhythm_chart_layout;
mod voices;
