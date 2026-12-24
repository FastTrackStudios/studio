mod support;
#[path = "tests/001_basic_structure.rs"]
mod basic_structure;
#[path = "tests/002_basic_chords.rs"]
mod basic_chords;
#[path = "tests/003_key_change.rs"]
mod key_change;
#[path = "tests/004_chord_memory.rs"]
mod chord_memory;
#[path = "tests/005_duration_test.rs"]
mod duration_test;
#[path = "tests/006_chord_duration_test.rs"]
mod chord_duration_test;
#[path = "tests/007_push_syntax.rs"]
mod push_syntax;
#[path = "tests/008_text_cues.rs"]
mod text_cues;
#[path = "tests/009_absolute_positions.rs"]
mod absolute_positions;
#[path = "tests/010_new_features_test.rs"]
mod new_features_test;
#[path = "tests/011_dynamic_markings.rs"]
mod dynamic_markings;
#[path = "tests/012_tempo_changes.rs"]
mod tempo_changes;
#[path = "tests/013_melody_system.rs"]
mod melody_system;
#[path = "tests/014_track_system.rs"]
mod track_system;
#[path = "tests/015_measure_expressions.rs"]
mod measure_expressions;
#[path = "tests/016_push_triplets.rs"]
mod push_triplets;
#[path = "tests/017_rhythm_notation.rs"]
mod rhythm_notation;
#[path = "tests/021_midi_import_thriller.rs"]
mod midi_import_thriller;
#[path = "tests/022_midi_import_thriller_v3.rs"]
mod midi_import_thriller_v3;
#[path = "tests/024_midi_import_movin_out.rs"]
mod midi_import_movin_out;
#[path = "tests/025_lyrics_integration.rs"]
mod lyrics_integration;
#[path = "tests/031_minimal_input.rs"]
mod minimal_input;
#[path = "tests/032_comments.rs"]
mod comments;
#[path = "tests/050_chart_view.rs"]
mod chart_view;
#[path = "tests/060_contextual_notation.rs"]
mod contextual_notation;
mod chordsheet_corpus;
mod convert;
mod edit_notes;
mod edit_vault;
mod chord_spellings;
mod cue_notes;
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

mod typing;

mod text_traps;
#[path = "tests/read_whole.rs"]
mod read_whole;

mod probe_edit;
