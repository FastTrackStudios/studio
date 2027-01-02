//! The table as something a program outside Studio depends on: its version,
//! when each action arrived, which are going away, and the old names of
//! those renamed.
//!
//! **The rule.** One version for the whole table ([`API_VERSION`],
//! `major.minor`): an agent, a script or a macro pins one thing.
//! - **Minor**: what breaks nobody. A new action (its line in [`ARRIVED`]),
//!   a new optional field, a new value a field takes, a wider range.
//! - **An alias or a deprecation**: a renamed action keeps answering to its
//!   old name ([`ALIASES`]), one that's going away says so ([`DEPRECATED`])
//!   and keeps running, each until the major version it names.
//! - **Major**: anything else a caller would notice. A name gone, a field
//!   gone or newly needed, a type or a range narrower, an action that now
//!   changes or destroys where it didn't.
//!
//! `reference/api/actions.json` is the table as published; the test beside
//! `action_surface::api` compares it with the table as it is and fails on
//! what would break a caller, with what to do instead.

use core::fmt;

use crate::Entry;

/// A version of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ApiVersion {
    pub major: u16,
    pub minor: u16,
}

impl ApiVersion {
    /// Version `major.minor`.
    #[must_use]
    pub const fn new(major: u16, minor: u16) -> ApiVersion {
        ApiVersion { major, minor }
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

/// The table's version now.
pub const API_VERSION: ApiVersion = ApiVersion::new(1, 85);

/// The first version published: what every action not in [`ARRIVED`] has
/// been there since.
const FIRST: ApiVersion = ApiVersion::new(1, 0);

/// The actions added since the first version, by full name, and the version
/// each came in.
pub const ARRIVED: &[(&str, ApiVersion)] = &[
    ("mastering.hear_mastering", ApiVersion::new(1, 85)),
    ("mastering.swap_mastering", ApiVersion::new(1, 85)),
    ("command.toggle_mix_check", ApiVersion::new(1, 84)),
    ("mix_check.check_mix", ApiVersion::new(1, 84)),
    ("edit.set_strength", ApiVersion::new(1, 83)),
    ("edit.put_back", ApiVersion::new(1, 81)),
    ("edit.lock_in_place", ApiVersion::new(1, 81)),
    ("edit_read.moved_clips", ApiVersion::new(1, 81)),
    ("listen.trace_sound", ApiVersion::new(1, 80)),
    ("effect_settings.key_from", ApiVersion::new(1, 79)),
    ("effect_settings.release_key", ApiVersion::new(1, 79)),
    ("effect_settings.set_effect_settings", ApiVersion::new(1, 78)),
    ("plugin_query.describe_effect", ApiVersion::new(1, 78)),
    ("plugin_query.list_effect_kinds", ApiVersion::new(1, 78)),
    ("listen.compare_sounds", ApiVersion::new(1, 76)),
    ("account.create_organisation", ApiVersion::new(1, 75)),
    ("account.invite", ApiVersion::new(1, 75)),
    ("account.join_organisation", ApiVersion::new(1, 75)),
    ("account.remove_from_organisation", ApiVersion::new(1, 75)),
    ("clip_grid.add_scene", ApiVersion::new(1, 74)),
    ("clip_grid.rename_scene", ApiVersion::new(1, 74)),
    ("clip_grid.move_scene", ApiVersion::new(1, 74)),
    ("clip_grid.remove_scene", ApiVersion::new(1, 74)),
    ("clip_grid.set_clip", ApiVersion::new(1, 74)),
    ("clip_grid.remove_clip", ApiVersion::new(1, 74)),
    ("clip_grid.set_clip_follow", ApiVersion::new(1, 74)),
    ("clip_grid.set_quantize", ApiVersion::new(1, 74)),
    ("clip_launch.launch_clip", ApiVersion::new(1, 74)),
    ("clip_launch.launch_scene", ApiVersion::new(1, 74)),
    ("clip_launch.stop_track", ApiVersion::new(1, 74)),
    ("clip_launch.stop_clips", ApiVersion::new(1, 74)),
    ("clip_launch.back_to_arrangement", ApiVersion::new(1, 74)),
    ("clip_launch.record_clip", ApiVersion::new(1, 74)),
    ("read.get_clips", ApiVersion::new(1, 74)),
    ("command.toggle_clips", ApiVersion::new(1, 74)),
    ("command.toggle_performance", ApiVersion::new(1, 73)),
    ("audio_output.play_test_sound", ApiVersion::new(1, 72)),
    ("audio_output.allow_input", ApiVersion::new(1, 72)),
    ("command.show_start_here", ApiVersion::new(1, 72)),
    ("command.open_example_song", ApiVersion::new(1, 72)),
    ("command.bring_old_settings", ApiVersion::new(1, 72)),
    ("command.toggle_keyboard", ApiVersion::new(1, 71)),
    ("midi_device.virtual_control", ApiVersion::new(1, 71)),
    ("midi_device.virtual_bend", ApiVersion::new(1, 71)),
    ("command.step_browser", ApiVersion::new(1, 68)),
    ("command.bring_in_copy", ApiVersion::new(1, 67)),
    ("project_file.compare_copy", ApiVersion::new(1, 67)),
    ("project_file.merge_copy", ApiVersion::new(1, 67)),
    ("session.claim", ApiVersion::new(1, 66)),
    ("session.release_claim", ApiVersion::new(1, 66)),
    ("session.break_claim", ApiVersion::new(1, 66)),
    ("arrange.print_effects", ApiVersion::new(1, 64)),
    ("command.print_effects", ApiVersion::new(1, 64)),
    ("midi_item.set_notes_voice", ApiVersion::new(1, 63)),
    ("midi_item.set_notes_staff", ApiVersion::new(1, 63)),
    ("midi_item.set_notes_written", ApiVersion::new(1, 63)),
    ("midi_item.mark_notes", ApiVersion::new(1, 63)),
    ("midi_editor.set_midi_staff", ApiVersion::new(1, 63)),
    ("read.get_score", ApiVersion::new(1, 63)),
    ("recorder.capture_recent", ApiVersion::new(1, 63)),
    ("recording.set_midi_merge", ApiVersion::new(1, 63)),
    ("recording.set_input_quantize", ApiVersion::new(1, 63)),
    ("midi_item.restore_played", ApiVersion::new(1, 63)),
    ("midi_item.forget_played", ApiVersion::new(1, 63)),
    ("midi_editor.set_midi_step", ApiVersion::new(1, 63)),
    ("command.midi_tie_notes", ApiVersion::new(1, 63)),
    ("standby.stand_by", ApiVersion::new(1, 62)),
    ("standby.stand_alone", ApiVersion::new(1, 62)),
    ("standby.take_over", ApiVersion::new(1, 62)),
    ("standby.give_back", ApiVersion::new(1, 62)),
    ("standby.set_policy", ApiVersion::new(1, 62)),
    ("read.get_standby", ApiVersion::new(1, 62)),
    ("setlist.set_entry_timecode", ApiVersion::new(1, 61)),
    ("control_surface.set_guard", ApiVersion::new(1, 61)),
    ("command.toggle_show_buttons", ApiVersion::new(1, 61)),
    ("session.seat", ApiVersion::new(1, 60)),
    ("player_click.set_players_click", ApiVersion::new(1, 60)),
    ("read.get_players_clicks", ApiVersion::new(1, 60)),
    ("command.toggle_players", ApiVersion::new(1, 60)),
    ("command.toggle_collect", ApiVersion::new(1, 59)),
    ("package.collect", ApiVersion::new(1, 59)),
    ("package.check_package", ApiVersion::new(1, 59)),
    ("package.bring_in", ApiVersion::new(1, 59)),
    ("read.get_needs", ApiVersion::new(1, 59)),
    ("call.say", ApiVersion::new(1, 58)),
    ("call.clear", ApiVersion::new(1, 58)),
    ("call.set_spoken", ApiVersion::new(1, 58)),
    ("read.get_call", ApiVersion::new(1, 58)),
    ("setlist.set_entry_patches", ApiVersion::new(1, 57)),
    ("midi_device.set_patch_lead", ApiVersion::new(1, 57)),
    ("show_log.start_log", ApiVersion::new(1, 56)),
    ("show_log.stop_log", ApiVersion::new(1, 56)),
    ("read.get_show_log", ApiVersion::new(1, 56)),
    ("read.get_show_report", ApiVersion::new(1, 56)),
    ("show_mode.enter_show", ApiVersion::new(1, 56)),
    ("show_mode.leave_show", ApiVersion::new(1, 56)),
    ("show_mode.start_listening", ApiVersion::new(1, 85)),
    ("show_mode.stop_listening", ApiVersion::new(1, 85)),
    ("show_mode.check_show", ApiVersion::new(1, 56)),
    ("read.get_show_mode", ApiVersion::new(1, 56)),
    ("show_recording.start_show_recording", ApiVersion::new(1, 56)),
    ("show_recording.stop_show_recording", ApiVersion::new(1, 56)),
    ("show_recording.set_inputs", ApiVersion::new(1, 56)),
    ("show_recording.set_prints", ApiVersion::new(1, 56)),
    ("show_recording.set_with_show", ApiVersion::new(1, 56)),
    ("show_recording.drop_marker", ApiVersion::new(1, 56)),
    ("read.get_show_recording", ApiVersion::new(1, 56)),
    ("project_file.import_show", ApiVersion::new(1, 56)),
    ("command.toggle_show", ApiVersion::new(1, 56)),
    ("command.toggle_takes_panel", ApiVersion::new(1, 55)),
    ("mixer.arm_all", ApiVersion::new(1, 55)),
    ("recorder.restart_recording", ApiVersion::new(1, 55)),
    ("recording.set_click_when", ApiVersion::new(1, 55)),
    ("timeline.show_takes_from", ApiVersion::new(1, 54)),
    ("session.gather", ApiVersion::new(1, 53)),
    ("script_state.set_script_state", ApiVersion::new(1, 52)),
    ("script_state.remove_script_state", ApiVersion::new(1, 52)),
    ("transport.set_play_preserve_pitch", ApiVersion::new(1, 51)),
    ("listen.audition", ApiVersion::new(1, 50)),
    ("mix_snapshot.set_recall_safe", ApiVersion::new(1, 49)),
    ("mix_snapshot.write_snapshot", ApiVersion::new(1, 49)),
    ("command.toggle_performer", ApiVersion::new(1, 48)),
    ("macros.export_macro", ApiVersion::new(1, 65)),
    ("macros.import_macro", ApiVersion::new(1, 65)),
    ("macros.review_macro", ApiVersion::new(1, 65)),
    ("perform.set_stem_mute", ApiVersion::new(1, 47)),
    ("perform.set_stem_level", ApiVersion::new(1, 47)),
    ("perform.reset_stems", ApiVersion::new(1, 47)),
    ("perform.start_pad", ApiVersion::new(1, 47)),
    ("perform.stop_pad", ApiVersion::new(1, 47)),
    ("perform.set_pad_level", ApiVersion::new(1, 47)),
    ("perform.nudge_tempo", ApiVersion::new(1, 47)),
    ("perform.reset_tempo", ApiVersion::new(1, 47)),
    ("setlist.set_entry_stems", ApiVersion::new(1, 47)),
    ("setlist.set_entry_pad", ApiVersion::new(1, 47)),
    ("transport.set_play_rate_at", ApiVersion::new(1, 47)),
    ("routing.set_ears_only", ApiVersion::new(1, 46)),
    ("routing.set_output_audience", ApiVersion::new(1, 46)),
    ("perform.vamp_section", ApiVersion::new(1, 45)),
    ("perform.release_vamp", ApiVersion::new(1, 45)),
    ("perform.jump_to_section", ApiVersion::new(1, 45)),
    ("perform.next_section", ApiVersion::new(1, 45)),
    ("perform.previous_section", ApiVersion::new(1, 45)),
    ("perform.repeat_section", ApiVersion::new(1, 45)),
    ("perform.skip_section", ApiVersion::new(1, 45)),
    ("perform.stop_set_at", ApiVersion::new(1, 45)),
    ("perform.count_in", ApiVersion::new(1, 45)),
    ("perform.cancel_queued", ApiVersion::new(1, 45)),
    ("transport.locate_at", ApiVersion::new(1, 45)),
    ("transport.stop_at", ApiVersion::new(1, 45)),
    ("set_playback.prepare_song", ApiVersion::new(1, 44)),
    ("set_playback.release_song", ApiVersion::new(1, 44)),
    ("set_playback.set_memory_budget", ApiVersion::new(1, 44)),
    ("read.get_set_prepared", ApiVersion::new(1, 44)),
    ("command.midi_edit_inline", ApiVersion::new(1, 43)),
    ("midi_editor.edit_midi_inline", ApiVersion::new(1, 43)),
    ("midi_editor.set_midi_inline_rows", ApiVersion::new(1, 43)),
    ("command.midi_hear_notes", ApiVersion::new(1, 42)),
    ("midi_audition.hear_notes", ApiVersion::new(1, 42)),
    ("midi_audition.solo_items", ApiVersion::new(1, 42)),
    ("midi_chase.set_midi_chase", ApiVersion::new(1, 42)),
    ("midi_editor.hear_midi_edits", ApiVersion::new(1, 42)),
    ("midi_editor.solo_midi_items", ApiVersion::new(1, 42)),
    ("effects.set_modulation", ApiVersion::new(1, 41)),
    ("effects.remove_modulation", ApiVersion::new(1, 41)),
    ("automation.bake_modulation", ApiVersion::new(1, 41)),
    ("command.midi_change_velocity", ApiVersion::new(1, 40)),
    ("command.midi_insert_note", ApiVersion::new(1, 40)),
    ("command.midi_lengthen_notes", ApiVersion::new(1, 40)),
    ("command.midi_move_cursor", ApiVersion::new(1, 40)),
    ("midi_editor.set_midi_cursor", ApiVersion::new(1, 40)),
    ("midi_item.nudge_note_length", ApiVersion::new(1, 40)),
    ("command.toggle_big_clock", ApiVersion::new(1, 39)),
    ("command.toggle_overview", ApiVersion::new(1, 39)),
    ("timeline.set_clock", ApiVersion::new(1, 39)),
    ("timeline.show_overview", ApiVersion::new(1, 39)),
    ("command.toggle_track_organizer", ApiVersion::new(1, 38)),
    ("song_tracks.use_golden_template", ApiVersion::new(1, 38)),
    ("song_tracks.use_no_template", ApiVersion::new(1, 38)),
    ("song_tracks.use_template", ApiVersion::new(1, 38)),
    ("command.insert_section", ApiVersion::new(1, 37)),
    ("command.toggle_mark_manager", ApiVersion::new(1, 37)),
    ("timeline.show_mark_lane", ApiVersion::new(1, 37)),
    ("command.toggle_multi_tool", ApiVersion::new(1, 36)),
    ("audio_editor_view.set_drawn", ApiVersion::new(1, 35)),
    ("audio_editor_view.set_spectral_range", ApiVersion::new(1, 35)),
    ("arrange_read.item_levels", ApiVersion::new(1, 33)),
    ("audio_editor_view.set_item_line", ApiVersion::new(1, 33)),
    ("audio_editor_view.show_takes", ApiVersion::new(1, 33)),
    ("midi_editor.focus_midi_item", ApiVersion::new(1, 34)),
    ("midi_editor.lock_midi_item", ApiVersion::new(1, 34)),
    ("midi_editor.show_midi_item", ApiVersion::new(1, 34)),
    ("midi_item.edit_items", ApiVersion::new(1, 34)),
    ("midi_item.move_notes_to_item", ApiVersion::new(1, 34)),
    ("midi_selection.select_beside", ApiVersion::new(1, 34)),
    ("automation.automate_by_section", ApiVersion::new(1, 34)),
    ("command.midi_apply_panel", ApiVersion::new(1, 34)),
    ("midi_editor.choose_midi_row", ApiVersion::new(1, 34)),
    ("midi_editor.fold_midi_rows", ApiVersion::new(1, 34)),
    ("midi_editor.forget_midi_preset", ApiVersion::new(1, 34)),
    ("midi_editor.hold_midi_tool", ApiVersion::new(1, 34)),
    ("midi_editor.keep_midi_preset", ApiVersion::new(1, 34)),
    ("midi_editor.recall_midi_preset", ApiVersion::new(1, 34)),
    ("midi_editor.set_midi_dial", ApiVersion::new(1, 34)),
    ("midi_editor.set_midi_groove", ApiVersion::new(1, 34)),
    ("midi_editor.set_midi_lanes", ApiVersion::new(1, 34)),
    ("midi_editor.set_midi_panel", ApiVersion::new(1, 34)),
    ("midi_editor.set_midi_tool", ApiVersion::new(1, 34)),
    ("midi_editor.type_midi_row", ApiVersion::new(1, 34)),
    ("midi_item.draw_expression", ApiVersion::new(1, 34)),
    ("midi_item.place_notes", ApiVersion::new(1, 34)),
    ("mix_snapshot.move_placed_snapshot", ApiVersion::new(1, 34)),
    ("mix_snapshot.place_snapshot", ApiVersion::new(1, 34)),
    ("mix_snapshot.remove_placed_snapshot", ApiVersion::new(1, 34)),
    ("note_map.add_note_name", ApiVersion::new(1, 34)),
    ("note_map.clear_note_names", ApiVersion::new(1, 34)),
    ("note_map.move_note_name", ApiVersion::new(1, 34)),
    ("note_map.remove_note_name", ApiVersion::new(1, 34)),
    ("note_map.set_note_name", ApiVersion::new(1, 34)),
    ("note_map.set_note_names", ApiVersion::new(1, 34)),
    ("macros.list_macros", ApiVersion::new(1, 32)),
    ("macros.save_macro", ApiVersion::new(1, 32)),
    ("macros.delete_macro", ApiVersion::new(1, 32)),
    ("macros.run_macro", ApiVersion::new(1, 32)),
    ("macros.record_macro", ApiVersion::new(1, 32)),
    ("revert.revert_step", ApiVersion::new(1, 31)),
    ("read.list_steps", ApiVersion::new(1, 31)),
    ("command.open_steps", ApiVersion::new(1, 31)),
    ("automation.carry_automation", ApiVersion::new(1, 28)),
    ("edit.move_event_marker", ApiVersion::new(1, 28)),
    ("command.toggle_review", ApiVersion::new(1, 26)),
    ("comments.add_comment", ApiVersion::new(1, 26)),
    ("comments.edit_comment", ApiVersion::new(1, 26)),
    ("comments.set_comment_done", ApiVersion::new(1, 26)),
    ("comments.remove_comment", ApiVersion::new(1, 26)),
    ("review.comment", ApiVersion::new(1, 26)),
    ("review.reply", ApiVersion::new(1, 26)),
    ("review.mark_done", ApiVersion::new(1, 26)),
    ("review.rewrite", ApiVersion::new(1, 26)),
    ("review.take_away", ApiVersion::new(1, 26)),
    ("review_read.list_comments", ApiVersion::new(1, 26)),
    ("review_read.wait_for_comments", ApiVersion::new(1, 26)),
    ("effects.set_block_text", ApiVersion::new(1, 26)),
    ("effects.put_macro", ApiVersion::new(1, 26)),
    ("effects.move_macro", ApiVersion::new(1, 26)),
    ("effects.set_macro_set", ApiVersion::new(1, 26)),
    ("timeline.set_snap_targets", ApiVersion::new(1, 27)),
    ("timeline.set_follow_mode", ApiVersion::new(1, 28)),
    ("command.step_region", ApiVersion::new(1, 28)),
    ("timeline.cycle_ripple", ApiVersion::new(1, 19)),
    ("timeline.set_group_follow", ApiVersion::new(1, 30)),
    ("arrange.glue_items", ApiVersion::new(1, 19)),
    ("command.glue_items", ApiVersion::new(1, 19)),
    ("command.insert_time", ApiVersion::new(1, 19)),
    ("command.cycle_ripple", ApiVersion::new(1, 19)),
    ("key_bindings.set_reaper_keys", ApiVersion::new(1, 20)),
    ("command.toggle_piano_roll", ApiVersion::new(1, 20)),
    ("command.insert_track", ApiVersion::new(1, 20)),
    ("command.insert_region", ApiVersion::new(1, 20)),
    ("command.next_take", ApiVersion::new(1, 20)),
    ("command.previous_take", ApiVersion::new(1, 20)),
    ("command.split_selection", ApiVersion::new(1, 20)),
    ("command.group_items", ApiVersion::new(1, 20)),
    ("command.ungroup_items", ApiVersion::new(1, 20)),
    ("command.select_groups", ApiVersion::new(1, 20)),
    ("command.split_right", ApiVersion::new(1, 20)),
    ("command.cursor_left", ApiVersion::new(1, 20)),
    ("command.cursor_right", ApiVersion::new(1, 20)),
    ("command.extend_left", ApiVersion::new(1, 20)),
    ("command.extend_right", ApiVersion::new(1, 20)),
    ("command.previous_edge", ApiVersion::new(1, 20)),
    ("command.next_edge", ApiVersion::new(1, 20)),
    ("command.clear_time", ApiVersion::new(1, 20)),
    ("command.paste_insert", ApiVersion::new(1, 20)),
    ("command.insert_eq", ApiVersion::new(1, 20)),
    ("command.insert_compressor", ApiVersion::new(1, 20)),
    ("command.next_grid", ApiVersion::new(1, 20)),
    ("command.previous_grid", ApiVersion::new(1, 20)),
    ("command.toggle_takes", ApiVersion::new(1, 20)),
    ("command.nudge_time_left", ApiVersion::new(1, 20)),
    ("command.nudge_time_right", ApiVersion::new(1, 20)),
    ("command.normalize_peaks", ApiVersion::new(1, 20)),
    ("command.normalize_together", ApiVersion::new(1, 20)),
    ("command.cut_area", ApiVersion::new(1, 20)),
    ("command.shift_range_left", ApiVersion::new(1, 20)),
    ("command.shift_range_right", ApiVersion::new(1, 20)),
    ("command.project_start", ApiVersion::new(1, 20)),
    ("command.project_end", ApiVersion::new(1, 20)),
    ("command.previous_mark", ApiVersion::new(1, 20)),
    ("command.next_mark", ApiVersion::new(1, 20)),
    ("command.smart_copy", ApiVersion::new(1, 20)),
    ("command.smart_cut", ApiVersion::new(1, 20)),
    ("command.smart_duplicate", ApiVersion::new(1, 20)),
    ("arrange_read.zero_crossing", ApiVersion::new(1, 21)),
    ("command.toggle_volume_envelope", ApiVersion::new(1, 21)),
    ("command.toggle_pan_envelope", ApiVersion::new(1, 21)),
    ("command.peaks_up", ApiVersion::new(1, 21)),
    ("command.peaks_down", ApiVersion::new(1, 21)),
    ("command.next_zero", ApiVersion::new(1, 21)),
    ("command.previous_zero", ApiVersion::new(1, 21)),
    ("command.play_hovered_take", ApiVersion::new(1, 21)),
    ("automation.set_automation_follows_items", ApiVersion::new(1, 22)),
    ("command.toggle_automation_follows_items", ApiVersion::new(1, 22)),
    ("command.select_next_item", ApiVersion::new(1, 18)),
    ("tuning.set_tuned_transition", ApiVersion::new(1, 17)),
    ("setlist.set_entry_master", ApiVersion::new(1, 16)),
    ("listen.compare", ApiVersion::new(1, 29)),
    ("listen.album", ApiVersion::new(1, 16)),
    ("listen.start_bounce", ApiVersion::new(1, 15)),
    ("listen.read_bounce", ApiVersion::new(1, 15)),
    ("routing.set_send_output", ApiVersion::new(1, 13)),
    ("chart_view.type_frets", ApiVersion::new(1, 12)),
    ("chart_view.type_dynamic", ApiVersion::new(1, 12)),
    ("chart.set_pickup", ApiVersion::new(1, 12)),
    ("chart.transpose_chart", ApiVersion::new(1, 11)),
    ("chart.transpose_chart_to", ApiVersion::new(1, 11)),
    ("chart.insert_bars", ApiVersion::new(1, 10)),
    ("chart.remove_bars", ApiVersion::new(1, 10)),
    ("chart_view.insert_bar_before", ApiVersion::new(1, 10)),
    ("chart.set_syllables", ApiVersion::new(1, 9)),
    ("chart_view.flip_stem", ApiVersion::new(1, 8)),
    ("comping.audition_lane", ApiVersion::new(1, 7)),
    ("chart_view.select_whole_chord", ApiVersion::new(1, 6)),
    // Since 1.6 as `select_similar`, a name `midi_selection` had already.
    ("chart_view.select_similar_notes", ApiVersion::new(1, 6)),
    ("chart_view.select_similar_in_range", ApiVersion::new(1, 6)),
    ("chart_view.exchange_voices", ApiVersion::new(1, 6)),
    ("chart_view.toggle_note_mark", ApiVersion::new(1, 6)),
    ("chart_view.add_grace_note", ApiVersion::new(1, 6)),
    ("chart_view.regroup_rhythms", ApiVersion::new(1, 6)),
    ("chart_view.extend_to_next_note", ApiVersion::new(1, 6)),
    ("chart_view.insert_note", ApiVersion::new(1, 5)),
    ("chart_view.enter_pitch", ApiVersion::new(1, 4)),
    ("chart_view.chart_paste_half", ApiVersion::new(1, 3)),
    ("chart_view.chart_paste_double", ApiVersion::new(1, 3)),
    ("chart_view.chart_swap", ApiVersion::new(1, 3)),
    ("chart_view.extend_chart_selection_bar", ApiVersion::new(1, 2)),
    ("chart_view.extend_chart_to_first", ApiVersion::new(1, 2)),
    ("chart_view.extend_chart_to_last", ApiVersion::new(1, 2)),
    ("chart_view.select_whole_chart", ApiVersion::new(1, 2)),
    ("tuning.set_tuned_notes", TUNING),
    ("tuning.move_tuned_notes", TUNING),
    ("tuning.set_tuned_pitch", TUNING),
    ("tuning.snap_tuned_notes", TUNING),
    ("tuning.set_tuned_drift", TUNING),
    ("tuning.set_tuned_vibrato", TUNING),
    ("tuning.set_tuned_formant", TUNING),
    ("tuning.set_tuned_gain", TUNING),
    ("tuning.set_tuned_time", TUNING),
    ("tuning.split_tuned_note", TUNING),
    ("tuning.join_tuned_notes", TUNING),
    ("tuning.reset_tuned_notes", TUNING),
    ("tuning.bypass_tuning", TUNING),
    ("tuning.clear_tuning", TUNING),
    ("tuner.analyse_takes", TUNING),
    ("tuner.render_tuned_take", TUNING),
    ("tuning_read.list_tuned_notes", TUNING),
    ("tuning_read.propose_tuning", TUNING),
    ("tuning_read.measure_tuning", TUNING),
    ("tuning_read.get_sung_curve", TUNING),
    ("effects.set_layer_notes", ApiVersion::new(1, 23)),
    ("automation.smooth_span", ApiVersion::new(1, 24)),
    ("command.toggle_envelope_manager", ApiVersion::new(1, 25)),
];

/// Vocal tuning, note by note.
const TUNING: ApiVersion = ApiVersion::new(1, 1);

/// An action that's going away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deprecated {
    /// Its full name.
    pub name: &'static str,
    pub since: ApiVersion,
    /// The action to use instead, by full name.
    pub replaced_by: Option<&'static str>,
    /// The major version it's gone in.
    pub removed_in: u16,
}

/// The actions going away. Each still runs.
pub const DEPRECATED: &[Deprecated] = &[];

/// An action's old name, still answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alias {
    /// The full name it had.
    pub old: &'static str,
    /// The full name it has.
    pub new: &'static str,
    pub since: ApiVersion,
    /// The major version the old name is gone in.
    pub removed_in: u16,
}

/// The renamed actions. An old name runs the new action.
pub const ALIASES: &[Alias] = &[
    Alias {
        old: "automation.carry_over",
        new: "automation.carry_automation",
        since: ApiVersion::new(1, 28),
        removed_in: 2,
    },
    Alias {
        old: "edit.move_marker",
        new: "edit.move_event_marker",
        since: ApiVersion::new(1, 28),
        removed_in: 2,
    },
    Alias {
        old: "audio_editor.fill_gaps",
        new: "audio_editor.fill_shown_gaps",
        since: ApiVersion::new(1, 5),
        removed_in: 2,
    },
    Alias {
        old: "audio_editor.judge",
        new: "audio_editor.judge_list",
        since: ApiVersion::new(1, 5),
        removed_in: 2,
    },
    Alias {
        old: "chart_view.select_similar",
        new: "chart_view.select_similar_notes",
        since: ApiVersion::new(1, 13),
        removed_in: 2,
    },
];

/// The alias of `aliases` that `name` is the old name of.
#[must_use]
pub fn alias_in<'a>(aliases: &'a [Alias], name: &str) -> Option<&'a Alias> {
    aliases.iter().find(|alias| alias.old == name)
}

impl Entry {
    /// The version it arrived in.
    #[must_use]
    pub fn since(&self) -> ApiVersion {
        let full = self.name;
        ARRIVED
            .iter()
            .find(|(name, _)| is(name, full))
            .map_or(FIRST, |(_, version)| *version)
    }

    /// That it's going away, if it is.
    #[must_use]
    pub fn deprecated(&self) -> Option<&'static Deprecated> {
        let full = self.name;
        DEPRECATED.iter().find(|deprecated| is(deprecated.name, full))
    }
}

/// Whether `name` is `full` written out.
fn is(name: &str, full: crate::ActionName) -> bool {
    name.split_once('.')
        .is_some_and(|(contract, action)| contract == full.contract && action == full.action)
}
