//! `engraver`'s integration tests, one binary (`cargo nextest run -p engraver`).
//! Each module is the test file of its name: `cargo nextest run
//! -p engraver -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

#[path = "018_visual_rhythm.rs"]
mod _018_visual_rhythm;
#[path = "019_measure_width_consistency.rs"]
mod _019_measure_width_consistency;
#[path = "020_horizontal_spacing_diagnostic.rs"]
mod _020_horizontal_spacing_diagnostic;
#[path = "027_stop_signs.rs"]
mod _027_stop_signs;
#[path = "028_feature_showcase.rs"]
mod _028_feature_showcase;
#[path = "029_melody_pitch.rs"]
mod _029_melody_pitch;
#[path = "030_compound_meter.rs"]
mod _030_compound_meter;
mod chart_paint_bench;
mod chart_theme;
mod chordsheet_engraving;
mod cue_layout;
mod element_highlight;
mod glyph_fallback;
mod header_only_charts;
mod input_bars;
mod lyric_lane_pdf;
mod one_pipeline;
mod playback_cursor;
mod push_action;
mod push_chords;
mod rhythm_chart_layout;
mod voices;
