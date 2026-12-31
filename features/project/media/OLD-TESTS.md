# The old engine's own tests

What old Studio (`6985ad98f`, `crates/studio-engine/daw/standalone`) tested
and the rewrite had under no test of the same name: 89 of its 223 tests, and
what stands for each now (and for one more, `pcm_file_reads_back_samples`, whose
reader nothing used and is gone). The others are here by their old names.
What stands for a test covers the same behaviour; its numbers may differ.
Paths are from `src/` there; "engine" is `apps/studio/engine-assembly`.

## Files read as they play, and what is held in memory

| Old test | Now |
|---|---|
| `streamed`: `the_window_ahead_of_the_playhead_fills_and_reads_true` | `the_reader_fills_a_window_with_what_decoding_whole_gives` (`media-store`), `a_reader_that_keeps_up_plays_sample_for_sample_what_decoding_whole_plays` (`audio-item-player`) |
| `streamed`: `a_jump_decodes_its_own_chunk_first_and_evicts_what_is_behind` | `a_window_is_given_to_the_reader_while_it_is_reading`, `opening_seek_prefers_the_latest_deadline_without_losing_jobs`, `a_seek_misses_until_the_reader_comes_and_a_loop_back_to_the_start_doesnt`. A window is a ring, so what is behind is written over, not evicted |
| `streamed`: `the_last_chunk_is_short_and_the_end_reads_silence` | `short_takes_match_the_source_across_blocks_and_a_partial_last_block` |
| `streamed`: `a_take_short_of_its_bytes_waits_for_more_rather_than_decoding_again` | A song arriving is played from its files once they are whole: `a_song_arriving_byte_by_byte_becomes_local` (`streaming-store`), `a_file_that_comes_late_or_is_written_over_wakes_whoever_plays_it` |
| `streamed`: `a_streamed_take_s_waveform_is_its_whole_proxy_once_every_byte_is_here` | `a_songs_media_gets_its_proxies_and_peaks_then_keeps_them`, `a_missing_file_draws_from_the_peaks_its_session_carries`: the peaks travel with the song |
| `source_cache`: `a_file_loads_once_while_it_is_played`, `different_files_are_different_sources` | `loading_again_gives_the_same_media` (`media-conformance`), `the_same_name_in_two_folders_is_two_files_and_a_full_path_is_found_by_its_name` |
| `source_cache`: `a_file_nothing_plays_is_unloaded` | `files_nothing_plays_are_let_go_and_those_playing_kept`, `another_setlist_lets_go_of_the_files_of_the_one_before` |
| `source_cache`: `a_failed_load_is_tried_again` | `a_missing_file_fails_at_once_and_an_unreadable_one_until_its_written_again` |
| `source_cache`: `the_same_bytes_are_the_same_media_and_other_bytes_are_not`, `a_file_and_a_link_to_it_are_the_same_media` | Not built: one copy in memory for two files of the same bytes. A file is known by its path, so a copy or a link is held on its own; finding a moved file does compare what two files hold (`files_of_one_size_are_the_same_only_when_they_hold_the_same`) |
| `source`: `pcm_file_reads_back_samples` | `blocks_match_scalar_across_seeks_and_stop_at_partial_samples` (`audio-files`) |
| `materialize`: `each_file_once_in_the_order_it_is_first_heard` | `opening_requests_only_the_first_audio_and_render_restores_the_rest`, `opening_seek_puts_the_destination_before_the_remaining_tracks` (engine) |
| `materialize`: `two_takes_of_one_wav_play_one_mapping`, `two_takes_of_one_decoded_file_hold_one_decode`, `takes_loaded_on_first_read_share_one_mapping` | `loading_again_gives_the_same_media`; streamed, `looped_slices_of_one_take_share_its_window_and_play_unlooped`, `hundreds_of_cuts_about_a_file_are_read_through_a_few_windows` |

**The memory budget** the old cache lacked: the songs of a set are held
ready inside one, and let go past it. `a_smaller_budget_lets_songs_go_and_a_bigger_one_brings_them_back`,
`a_set_too_big_for_its_budget_hands_over_on_the_sample_and_gives_the_memory_back`,
`a_song_is_held_and_let_go_by_name_and_refused_past_the_budget` (engine),
`songs_behind_are_let_go_first_and_those_asked_for_come_first` (`set-playback`); the
sampler's: `eviction_removes_largest_samples_until_under_budget` (`sample-stream`).

**A range written to a file** is a render over the time selection, a job like any
other: `a_track_s_selected_range_is_written_by_a_job` (`render-engine`).

## Finding files, and reading a REAPER project

| Old test | Now |
|---|---|
| `media_bay/resolver`: `a_missing_source_is_found_by_its_proxy` | `a_missing_file_plays_its_proxy_and_without_one_is_offline`, `a_proxy_drops_the_extension_into_a_proxies_folder` |
| `media_bay/resolver`: `a_missing_source_is_found_by_its_proxy_in_the_mirrored_layout` | Not applicable: a proxy has one place, beside its file |
| `media_bay/resolver`: `url_escapes_spaces_and_special` | Not applicable: media goes between devices over the session's own link, not by URL |
| `project_loader`: `finds_a_plugin_in_nested_vendor_folders_but_not_inside_bundles` | `bundles_are_found_by_their_formats_ending_and_none_inside_another` (`plugin-scan`) |
| `project_loader`: `each_project_s_media_is_anchored_to_its_own_folder`, `a_relative_folder_anchors_absolutely` | `a_file_of_the_song_s_own_is_named_from_its_folder` (`rpp-to-project`), `the_same_name_in_two_folders_is_two_files_and_a_full_path_is_found_by_its_name` (`media-store`) |
| `project_loader`: `an_item_saved_with_a_negative_length_opens_empty` | `an_item_of_negative_length_is_recoverable_and_silent` |
| `project_loader`: `only_a_flagged_colour_field_is_a_colour`, `a_receive_lands_on_the_channels_it_names` | Ported here, in `rpp-to-project/src/carry.rs`. Corrected: a receive of no sound is none, not zero channels |
| `rpp_state`: `a_clap_state_round_trips`, `clap_skips_header_preamble` | `effects_are_carried_as_their_id_and_raw_state_with_their_envelopes`, `sends_outputs_and_a_plug_in_with_its_state_come_back` |
| `rpp_state`: `empty_input_decodes_to_empty_blob`, `synthetic_header_round_trips_component_and_controller`, `real_melda_mutility_chunk_decodes_to_dawstate` | `a_vst3_state_gives_back_its_component_and_controller`, `a_chunk_too_short_for_its_values_is_given_as_it_is`, `a_vst3_opens_by_its_class_id_with_its_own_state_as_its_host_keeps_it` |

## What is heard

| Old test | Now |
|---|---|
| `declick`: `playing_on_and_a_loop_wrap_are_not_jumps` | `played_ahead_a_loop_wraps_where_the_transport_does`, `a_loop_wrap_jumps_on_the_frame` |
| `declick`: `a_jump_with_little_latency_plays_the_old_place_on_to_fade_it`, `a_jump_with_latency_enough_fades_where_it_is_heard` | `a_locate_while_playing_is_declicked_rendered_whole`, `…_rendered_ahead`, `a_locate_is_declicked_where_it_is_heard_rendered_whole`, `…_rendered_ahead`, `a_locate_meets_from_its_first_frame_shorter_than_the_declick`, `…_longer_than_the_declick` |
| `render/automation_tests`: `a_clap_parameter_follows_its_envelope_within_a_twentieth_of_a_db_at_every_frame`, `played_at_each_blocks_start_the_same_envelope_is_a_staircase`; `render/envelope`: `an_automated_parameter_follows_its_envelope` | `automating_a_hosted_plug_ins_gain_is_heard_in_reapers_steps_from_the_first_frame`, `a_value_at_frame_n_is_heard_from_frame_n`. A hosted plug-in is told in steps, as REAPER tells it; our own effects on every frame |
| `render/automation_tests`: `a_flat_lane_sends_at_most_one_event_a_block`; `render/envelope`: `a_flat_lane_sends_one_event_a_block` | `per_frame_a_ramp_is_told_on_every_frame_it_moves_and_a_flat_stretch_never` (`effect-slot`) |
| `render/automation_tests`: `an_offline_render_plays_automation_as_the_live_one_does` | `offline_live_and_ahead_null` |
| `render/automation_tests`: `playing_automation_as_timed_events_allocates_nothing_the_render_did_not`; `render/envelope`: `scheduling_allocates_nothing` | `an_effect_allocates_nothing_through_automation_a_granted_latency_and_its_own_gestures`, `no_built_in_allocates_or_frees_on_the_audio_thread_while_every_parameter_moves_under_load` |
| `render/automation_tests`: `a_set_parameter_reaches_a_plugin_that_is_not_processing` | `stopped_clap_editor_gesture_survives_save_and_reopen`, `saving_an_active_editor_without_another_block_flushes_its_gesture_once` |
| `render/envelope`: `a_moving_segment_is_sent_every_step_on_the_curve` | `stepped_a_ramp_is_told_once_per_step_on_the_grid_and_on_its_points_valued_on_those_frames` |
| `render/envelope`: `a_jump_lands_on_its_frame` | `stepped_a_jump_is_told_on_its_frame` |
| `render/envelope`: `where_events_fall_does_not_depend_on_the_block_size` | `where_values_are_told_does_not_depend_on_the_block_size` |
| `render/envelope`: `a_full_buffer_cuts_lanes_short_but_every_lane_starts_the_block` | `a_queue_full_of_late_values_is_played_over_two_blocks_without_allocating`: nothing is cut |
| `render/envelope`: `a_stored_value_goes_out_unless_a_lane_plays_it` | `a_hosted_plug_in_is_heard_as_its_values_say`, `replaced_lanes_let_go_of_what_the_old_ones_held` |
| `render/envelope_bench`: `envelope_bench` | `cost_per_block` (`strip-fader`), `what_a_route_costs` (`effect-slot`), both run by hand |
| `render/schedule`: `cells_hand_out_one_index_each` | Not applicable: a cell type of the old scheduler. `every_job_runs_once_per_batch`, `a_batch_sees_what_was_written_before_it_and_is_seen_after` |
| `render/stretch_render`: `a_tail_drawn_out_to_a_quarter_does_not_buzz` | Ported here, in `audio-item-player/src/tests/play.rs` |
| `render/stretch_render`: `a_take_played_at_speed_is_not_rendered` | Not applicable: nothing is rendered beforehand. `pitch_kept_at_rate_one_on_the_playhead_is_every_sample_as_it_is` |
| `routing`: `main_lands_on_configured_pair`, `phones_sum_is_main_plus_separate_guide`, `phones_sum_does_not_double_count_guide_on_main_pair`, `mute_zeros_main_but_keeps_phones_sum` | The ears' own mixes: `each_player_hears_their_own_click_count_and_guide_and_the_house_none`, `the_metronome_is_in_the_ears_and_not_the_house`, `a_send_of_the_click_to_the_house_is_refused` |
| `set_audio/null_output`: `only_the_name_null_chooses_it` | Not applicable: no output is chosen by a magic name. `the_engine_plays_two_seconds_to_the_null_device_with_no_dropout` |
| `set_audio`: `a_handoff_starts_the_next_song_on_its_frame` | `it_hands_over_on_the_sample` (`set-playback-conformance`), `a_setlist_plays_song_1_into_song_2_on_the_sample_then_goes_to_song_3` |
| `set_audio`: `two_playing_songs_sound_as_their_sum`, `removing_a_voice_silences_it_and_frees_its_transport`, `a_stopped_voice_only_opens_its_block` | `only_the_current_song_of_a_set_made_ready_sounds`, `the_hand_over_falls_on_its_sample_inside_a_block`, `a_pad_held_as_the_set_goes_on_does_not_ring_through_the_next_song`. Corrected: two songs sound together only across a hand-over |
| `metering`: `peak_hold_latches_then_decays` | `the_hold_falls_by_the_hold_decay_a_block_after_the_sound_stops` |
| `metering`: `db_conversion_floors_silence_and_tops_at_unity`, `bank_sizing_and_bounds` | `a_sine_at_minus_6_db_reads_its_peak_and_rms`. A strip has its own meter: there is no bank |
| `timeline`: `items_merge_at_their_positions_cut_at_their_ends`, `the_tempo_map_carries_the_renderers_own_seconds` | `notes_are_in_quarter_notes_through_the_tempo_map_however_it_changes`, `the_items_start_offset_and_end_cut_what_plays` (`midi-item-player`) |
| `timeline`: `muted_items_and_notes_are_left_out_a_looped_item_repeats` | `a_muted_item_or_one_with_nothing_in_it_is_no_timeline`, `a_looped_item_plays_its_content_again_each_time_round_cut_at_the_loop` |
| `timeline`: `a_claimed_track_delivers_no_item_midi_to_its_chain` | `a_plug_in_reading_its_tracks_timeline_is_given_its_notes_and_plays_them_itself` |

## Recording

| Old test | Now |
|---|---|
| `recording`: `always_new_uses_an_empty_track_s_first_lane_then_new_ones` | `always_new_uses_an_empty_tracks_first_lane_then_new_ones` |
| `recording`: `the_header_describes_a_mono_float_wav` | `probe_float_stereo_with_junk_chunk`, `promotion_and_each_interrupted_size_write_recover` (`audio-files`), `two_seconds_of_one_kilohertz_on_two_tracks_is_96000_frames` |

## The song as a document

| Old test | Now |
|---|---|
| `digest`: `the_fingerprint_is_the_digest_folded_and_moves_with_an_edit`, `a_song_that_holds_still_is_not_hashed_again`, `a_song_replaced_under_its_guid_is_hashed_afresh`, `a_plugin_is_read_again_only_when_it_may_have_changed`, `what_a_look_costs` | Not built: a digest of a project. The engine and every device play one document, so there is no second copy to check against it: `a_hundred_copies_converge_over_a_lossy_network` (`project-document`). Which plug-ins are read again: `only_an_instance_whose_editor_is_open_is_asked_what_it_changed` |
| `journal`: `a_reader_is_told_what_was_written_since_it_looked`, `a_change_to_every_value_is_everything`, `an_undo_step_is_what_it_changed` | Not applicable: a map of the old engine's own. The document keeps its history: `a_batch_is_all_or_nothing_one_undo_step_and_guarded_by_its_revision` |
| `fx`: `an_fx_chain_is_undone_on_the_engines_own_history` | `undoing_a_value_puts_the_running_plug_in_back` |
| `fx`: `a_clap_s_state_chunk_is_the_plugin_s_own` | `a_saved_state_loaded_into_a_new_instance_plays_the_same` |
| `item_ops`: `a_list_of_ops_is_applied_in_order_under_one_lock` | `a_batch_is_all_or_nothing_one_undo_step_and_guarded_by_its_revision` |
| `sync/daw`: `an_edit_to_one_song_never_blocks_another`, `a_write_publishes_revision_and_info` | `a_song_not_open_is_edited_undone_and_saved_while_another_plays`, `it_follows_the_document_while_playing_from_the_next_block` |
| `sync/stage`: `a_landed_project_is_the_one_built_and_leaves_the_stage`, `a_project_already_home_is_not_landed_over`, `the_transport_settings_made_on_the_stage_land_with_it`, `building_a_song_on_a_stage_does_not_stall_another_songs_reader` | Not applicable: no stage. A song is made ready beside the one playing: `a_setlist_opened_makes_every_song_ready_so_going_to_one_reads_nothing`, `another_song_opens_at_its_start_and_the_same_one_where_it_was` |
| `transport_sync`: `a_braced_uuid_guid_is_its_uuid`, `any_other_guid_hashes_stably`, `the_backend_is_send_sync_clone` | Not applicable: they turned a project's GUID into the old link's number. A session is known by its own id |
| `lib`: `it_counts_what_this_thread_allocates` | `freeing_on_the_audio_thread_is_caught_by_the_allocation_guard` |
