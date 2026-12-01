//! `keyflow-lang`'s integration tests, one binary (`cargo nextest run -p keyflow-lang`).
//! Each module is the test file of its name: `cargo nextest run
//! -p keyflow-lang -E 'test(/^<file>::/)'` runs one file's tests.
//! Written by `scripts/one-test-binary.py`: add a file to `tests/`, run it.

#[path = "001_basic_structure.rs"]
mod _001_basic_structure;
#[path = "002_basic_chords.rs"]
mod _002_basic_chords;
#[path = "003_key_change.rs"]
mod _003_key_change;
#[path = "004_chord_memory.rs"]
mod _004_chord_memory;
#[path = "005_duration_test.rs"]
mod _005_duration_test;
#[path = "006_chord_duration_test.rs"]
mod _006_chord_duration_test;
#[path = "007_push_syntax.rs"]
mod _007_push_syntax;
#[path = "008_text_cues.rs"]
mod _008_text_cues;
#[path = "009_absolute_positions.rs"]
mod _009_absolute_positions;
#[path = "010_new_features_test.rs"]
mod _010_new_features_test;
#[path = "011_dynamic_markings.rs"]
mod _011_dynamic_markings;
#[path = "012_tempo_changes.rs"]
mod _012_tempo_changes;
#[path = "013_melody_system.rs"]
mod _013_melody_system;
#[path = "014_track_system.rs"]
mod _014_track_system;
#[path = "015_measure_expressions.rs"]
mod _015_measure_expressions;
#[path = "016_push_triplets.rs"]
mod _016_push_triplets;
#[path = "017_rhythm_notation.rs"]
mod _017_rhythm_notation;
#[path = "021_midi_import_thriller.rs"]
mod _021_midi_import_thriller;
#[path = "022_midi_import_thriller_v3.rs"]
mod _022_midi_import_thriller_v3;
#[path = "024_midi_import_movin_out.rs"]
mod _024_midi_import_movin_out;
#[path = "025_lyrics_integration.rs"]
mod _025_lyrics_integration;
#[path = "031_minimal_input.rs"]
mod _031_minimal_input;
#[path = "032_comments.rs"]
mod _032_comments;
#[path = "050_chart_view.rs"]
mod _050_chart_view;
#[path = "060_contextual_notation.rs"]
mod _060_contextual_notation;
mod chordsheet_corpus;
mod convert;
mod edit_vault;
mod golden_round_trip;
mod lrc_lyric_lane;
mod midi_song_bennie_and_the_jets;
mod midi_song_broadview;
mod midi_song_cryin_mateus_asato;
mod midi_song_for_cryin_out_loud;
mod musicxml_midi_harmony;
mod praise_chart;
mod repeated_chord_durations;
mod roman_numeral_chart;
mod round_trip;
mod simile_in_parallel_line;
mod slash_repro;
mod snapshot_harness;
mod support;
