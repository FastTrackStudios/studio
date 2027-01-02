# Every action, version 1.88

Written from the action table by `UPDATE_API=1 cargo test -p action-surface --lib api` with [`reference/api/actions.json`](../../reference/api/actions.json), which has each one's arguments. An action's name is `contract.action`; the rule for what may change under it is in `features/control/actions/actions/src/api.rs`. `describe` (MCP) gives one's whole schema.

## command

| action | does | effect | takes | since |
|---|---|---|---|---|
| `toggle_stage_3d` | The 3D stage shown in the window it was pressed in, or hidden: the arrangement takes its room (Alt+V). | changes |  | 1.0 |
| `play_stop` | Play, or stop when playing (REAPER 40044). | changes |  | 1.0 |
| `play` | Play from the playhead. | changes |  | 1.0 |
| `stop` | Stop playing. | changes |  | 1.0 |
| `play_pause` | Play, or when playing stop where it's heard: a pause (40073, 1008). | changes |  | 1.0 |
| `go_to_start` | The playhead to the start (40042). | changes |  | 1.0 |
| `go_to_end` | The playhead to the song's end: its last item, region or marker (40043). | changes |  | 1.0 |
| `go_to_loop_start` | The playhead to the loop's start, or its end (40632, 40633). | changes |  | 1.0 |
| `go_to_loop_end` | The playhead to the loop's end (40633). | changes |  | 1.0 |
| `toggle_follow` | The arrangement following the playhead, or not (40036). | changes |  | 1.0 |
| `toggle_recording` | Start recording, or stop with the takes in (1013). | changes |  | 1.0 |
| `toggle_repeat` | Repeat (loop) on or off, over the time selection when there is one (1068). | changes |  | 1.0 |
| `toggle_metronome` | The metronome on or off. | changes |  | 1.0 |
| `move_cursor_bars` | The edit cursor `by` bars on (back when below zero; 40837, 40838). | changes | `by` | 1.0 |
| `move_cursor_beats` | The edit cursor `by` beats on: the arrangement's grid step (40646, 40647). | changes | `by` | 1.0 |
| `step_marker` | The edit cursor to the `by`th marker after it (before it below zero; 40173, 40172). | changes | `by` | 1.0 |
| `step_region` | The edit cursor to another region start, optionally on the sections lane only. | changes | `by`, `sections` | 1.28 |
| `go_to_marker` | The edit cursor to marker `number` (the number on it, else the `number`th from the start; 40161 to 40170). | changes | `number` | 1.0 |
| `insert_marker` | A marker at the edit cursor (40157). | changes |  | 1.0 |
| `undo` | Take back your last step. | changes |  | 1.0 |
| `redo` | Do again what undo took back. | changes |  | 1.0 |
| `step_track` | The track `by` below the one selected first (above below zero), selected; with `extend`, added to the selection (40285, 40286, 40421, 40420). | changes | `by`, `extend`? | 1.0 |
| `select_all_items` | Every item (40035, 40182). | changes |  | 1.0 |
| `select_items_on_selected_tracks` | Every item on the selected tracks (40528). | changes |  | 1.0 |
| `select_items_in_time_selection` | Every item that overlaps the time selection (40717). | changes |  | 1.0 |
| `time_selection_to_items` | The time selection over the selected items (40290). | changes |  | 1.0 |
| `clear_selection` | Nothing selected: no time selection, items, tracks or marks (40020, 40289). | changes |  | 1.0 |
| `delete_selected_items` | The selected items gone, as one step (40006, 40697). | destroys |  | 1.0 |
| `split_at_cursor` | The selected items under the edit cursor split there (40757). | changes |  | 1.0 |
| `copy_items` | Hold a copy of the selected items, or of what the razor areas cover (40698). | changes |  | 1.0 |
| `cut_items` | The same, taken out (40699). | changes |  | 1.0 |
| `paste_items` | What was copied or cut, at the edit cursor (42398). | changes |  | 1.0 |
| `duplicate_tracks` | Duplicate selected tracks with their descendants (40062). | changes |  | 1.0 |
| `wrap_tracks` | Put the selected tracks under a new folder. | changes |  | 1.0 |
| `dissolve_folders` | Lift the children of selected folders one level. | changes |  | 1.0 |
| `duplicate_items` | The selected items again, right after themselves (41295). | changes |  | 1.0 |
| `nudge_items` | The selected items `by` steps later (earlier below zero; 40118, 40119). | changes | `by`, `step` | 1.0 |
| `slip_items` | The sound in the selected items `by` steps on under their edges (40123, 40124). | changes | `by`, `step` | 1.0 |
| `trim_start_to_cursor` | The selected items' starts at the edit cursor (41305). | changes |  | 1.0 |
| `trim_end_to_cursor` | The selected items' ends at the edit cursor (41311). | changes |  | 1.0 |
| `fade_in_to_cursor` | The selected items fade in up to the edit cursor (40509). | changes |  | 1.0 |
| `fade_out_from_cursor` | The selected items fade out from the edit cursor (40510). | changes |  | 1.0 |
| `crossfade_items` | A crossfade wherever two of the selected items meet (40916). | changes |  | 1.0 |
| `glue_items` | Render selected audio items into a float WAV per track, before track effects. | changes |  | 1.19 |
| `print_effects` | Print what the tracks' MIDI effects play into their MIDI items, and turn the effects off. | changes |  | 1.64 |
| `insert_time` | Open a gap the length of the time selection. | changes |  | 1.19 |
| `cycle_ripple` | Cycle ripple editing through off, per track and all tracks. | changes |  | 1.19 |
| `toggle_automation_follows_items` | Carry track automation with arrangement edits. | changes |  | 1.22 |
| `toggle_piano_roll` | Show or hide the MIDI editor. | changes |  | 1.20 |
| `insert_track` | Add an empty track. | changes |  | 1.20 |
| `insert_region` | Make a region from the time selection. | changes |  | 1.20 |
| `insert_section` | A section of the song (a region on the sections' lane) over the time selection. | changes |  | 1.37 |
| `next_take` | Play the next take of the selected items. | changes |  | 1.20 |
| `keep_folder_take` | Keep the playing take of the selected folder item. | changes |  | 1.0 |
| `rank_folder_take` | Raise or lower the rating of the playing folder take. | changes | `up` | 1.0 |
| `previous_take` | Play the previous take of the selected items. | changes |  | 1.20 |
| `split_selection` | Split items at both ends of the time selection. | changes |  | 1.20 |
| `group_items` | Group selected items for editing. | changes |  | 1.20 |
| `ungroup_items` | Remove selected items from their edit groups. | changes |  | 1.20 |
| `select_groups` | Extend selection to entire item groups. | changes |  | 1.20 |
| `split_right` | Split at cursor and select the right pieces. | changes |  | 1.20 |
| `cursor_left` | Move the cursor one pixel left. | changes |  | 1.20 |
| `cursor_right` | Move the cursor one pixel right. | changes |  | 1.20 |
| `extend_left` | Extend the time selection left. | changes |  | 1.20 |
| `extend_right` | Extend the time selection right. | changes |  | 1.20 |
| `previous_edge` | Go to the previous item edge. | changes |  | 1.20 |
| `next_edge` | Go to the next item edge. | changes |  | 1.20 |
| `clear_time` | Clear the time selection. | changes |  | 1.20 |
| `paste_insert` | Paste items and make room on their tracks. | changes |  | 1.20 |
| `insert_eq` | Add the Session EQ on the selected track. | changes |  | 1.20 |
| `insert_compressor` | Add the Session compressor on the selected track. | changes |  | 1.20 |
| `next_grid` | Move the cursor to the next grid division. | changes |  | 1.20 |
| `previous_grid` | Move the cursor to the previous grid division. | changes |  | 1.20 |
| `toggle_takes` | Show or hide take lanes across tracks. | changes |  | 1.20 |
| `nudge_time_left` | Shift the time selection one pixel earlier. | changes |  | 1.20 |
| `nudge_time_right` | Shift the time selection one pixel later. | changes |  | 1.20 |
| `normalize_peaks` | Set each selected item’s peak to 0 dB. | changes |  | 1.20 |
| `normalize_together` | Raise or lower selected items together to peak at 0 dB. | changes |  | 1.20 |
| `cut_area` | Cut just the selected time from the selected items. | changes |  | 1.20 |
| `shift_range_left` | Move the time selection earlier by its length. | changes |  | 1.20 |
| `shift_range_right` | Move the time selection later by its length. | changes |  | 1.20 |
| `project_start` | Move edit and play cursors to the project start. | changes |  | 1.20 |
| `project_end` | Move edit and play cursors to the project end. | changes |  | 1.20 |
| `previous_mark` | Go to the previous marker or project start. | changes |  | 1.20 |
| `next_mark` | Go to the next marker or project end. | changes |  | 1.20 |
| `smart_copy` | Copy selected items within the time selection if set. | changes |  | 1.20 |
| `smart_cut` | Cut selected items within the time selection if set. | changes |  | 1.20 |
| `smart_duplicate` | Duplicate the selected part of the selected items. | changes |  | 1.20 |
| `toggle_volume_envelope` | Show or hide selected tracks’ volume envelopes. | changes |  | 1.21 |
| `toggle_pan_envelope` | Show or hide selected tracks’ pan envelopes. | changes |  | 1.21 |
| `peaks_up` | Magnify waveforms without changing audio. | changes |  | 1.21 |
| `peaks_down` | Reduce waveform magnification. | changes |  | 1.21 |
| `next_zero` | Move to the next zero crossing. | changes |  | 1.21 |
| `previous_zero` | Move to the previous zero crossing. | changes |  | 1.21 |
| `play_hovered_take` | Activate the take under the pointer. | changes |  | 1.21 |
| `join_items` | Selected pieces of one recording that still line up made one again (40548). | changes |  | 1.0 |
| `close_item_gaps` | The selected items moved up to each other, track by track. | changes |  | 1.0 |
| `ripple_delete` | What's selected taken out and what's later on its tracks moved up. | destroys |  | 1.0 |
| `change_item_gain` | The selected items `db` louder (quieter below zero; 41925, 41924). | changes | `db` | 1.0 |
| `reverse_items` | The selected items played backwards, or forwards again (41051). | changes |  | 1.0 |
| `add_stretch_marker` | A stretch marker at the cursor in the selected items, the sound where it was. | changes |  | 1.0 |
| `remove_stretch_marker` | The selected items' stretch marker nearest the cursor taken out. | changes |  | 1.0 |
| `clear_stretch_markers` | All the selected items' stretch markers taken out. | changes |  | 1.0 |
| `split_at_attacks` | The selected items split before each note or word. | changes |  | 1.0 |
| `next_attack` | The edit cursor to the next note, word or edge on the selected tracks (`back`: the one before; 40375, 40376). | changes | `back`? | 1.0 |
| `select_next_item` | Select the next item on this lane, or the previous one with `back`. | changes | `back`? | 1.18 |
| `swap_comp_area` | Quick-swap: on each selected track, the area of its comp under the edit cursor taken from the next lane down (or, `back`, up). | changes | `back`? | 1.0 |
| `flatten_comp` | On each selected track, the comp that plays made into plain items on a lane of its own, which plays then; the comp and its takes stay. | changes |  | 1.0 |
| `rate_take` | The selected takes, or the ones playing under the edit cursor on the selected tracks, rated 1 to 5 stars; 0 takes their rating away. | changes | `stars` | 1.0 |
| `mute_selected_items` | The selected items muted, or unmuted when all are (40719). | changes |  | 1.0 |
| `solo_selected_tracks` | The selected tracks soloed, or unsoloed when all are (40280). | changes |  | 1.0 |
| `mute_selected_tracks` | The selected tracks muted, or unmuted when all are (40281). | changes |  | 1.0 |
| `zoom_in` | Zoom in or out (1012, 1011). | changes |  | 1.0 |
| `zoom_out` | Zoom the arrangement out. | changes |  | 1.0 |
| `zoom_rows_in` | The tracks drawn taller or shorter: a step of the rows' zoom (40111, 40112). | changes |  | 1.0 |
| `zoom_rows_out` | The tracks drawn shorter: a step of the rows' zoom (40112). | changes |  | 1.0 |
| `zoom_all` | `z z`: the whole thing, the song start to end across and every track down. | changes |  | 1.0 |
| `zoom_toggle_horizontal` | `z h`: the time selection or the selected items across only, else the whole song. | changes |  | 1.0 |
| `zoom_song` | `z x`: the whole song, start to end (40295). | changes |  | 1.0 |
| `zoom_fit_tracks` | `z v`: every track, top to bottom (`_SWS_VZOOMFITMIN`). | changes |  | 1.0 |
| `zoom_toggle_tracks` | `z t`: the selected tracks fill the lanes, and the time selection when there is one. | changes |  | 1.0 |
| `zoom_selection` | `z s`: the time selection, else the selected items, across (`_SWS_ZOOMSITMIN`). | changes |  | 1.0 |
| `zoom_items` | `z f`: the selected items, across and down (`_SWS_ITEMZOOMMIN`). | changes |  | 1.0 |
| `zoom_back` | `z u` / `z r`: back and forward through the views zoomed to (40848, 40762). | changes |  | 1.0 |
| `zoom_forward` | `z r`: forward to the view zoomed back from (40762). | changes |  | 1.0 |
| `toggle_master_track` | Show or hide the master in the arrangement. | changes |  | 1.0 |
| `recall_track_view` | Recall a track layout in this window. | changes | `slot` | 1.0 |
| `toggle_mixer_master` | Pin or hide the master strip in the mixer. | changes |  | 1.0 |
| `toggle_progress_bar` | Show or hide the window’s song progress bar. | changes |  | 1.0 |
| `toggle_multi_tool` | The multi-tool's zones on or off: over the points selected on an envelope, and the velocities of the notes selected. | changes |  | 1.36 |
| `toggle_snap` | Snapping on or off (1157). | changes |  | 1.0 |
| `recall_screenset` | The workspace's screenset in slot `slot` (40454 to 40463). | changes | `slot` | 1.0 |
| `toggle_mixer` | The mixer shown in the window it was pressed in, or hidden: the arrangement takes its room (40078). | changes |  | 1.0 |
| `toggle_browser` | The browser shown in the window it was pressed in, or hidden (B). | changes |  | 1.0 |
| `step_browser` | The browser's pick moved `by` rows and heard: the next sound, or the one before. | changes | `by` | 1.68 |
| `toggle_inspector` | The inspector shown in the window it was pressed in, or hidden (I). | changes |  | 1.0 |
| `create_new_tracks` | A kind of instrument's tracks added at the selection, its folder and what's in it, as one step: the track templates of the Organize and Record modes' left toolbar (old Studio's `FTS_SESSION_CREATE_NEW_*`, the REAPER configuration's empty-TCP-area toolbar). | changes | `tracks` | 1.0 |
| `toggle_media_bay` | The Project Media Bay: every media file the session uses (REAPER's Project Bay, media tab). | changes |  | 1.0 |
| `toggle_fx_bay` | The FX Bay: every effect in the project (REAPER's Project Bay, FX tab). | changes |  | 1.0 |
| `toggle_effect_chain` | The picked track's whole effect chain: its layers, macros and modules. | changes |  | 1.0 |
| `toggle_review` | What everyone says about the mix, each at its moment in the song. | changes |  | 1.26 |
| `toggle_track_manager` | The Track Manager: every track as a row of a table (REAPER's). | changes |  | 1.0 |
| `toggle_mark_manager` | The Marker Manager: every marker, region and section as a row of a table (REAPER's Region/Marker Manager). | changes |  | 1.37 |
| `toggle_track_organizer` | Organize Tracks: what the song's track template would change on the selected tracks, each change ticked before it's made. | changes |  | 1.38 |
| `toggle_performance` | The performance meter: how busy the engine is, what sound it missed, and its heaviest tracks. | changes |  | 1.73 |
| `toggle_big_clock` | The big clock: where the song is, readable from across a room. | changes |  | 1.39 |
| `toggle_performer` | The performer's page: the set's sections, what's queued, how it stops, the song after and tonight's stems. | changes |  | 1.48 |
| `toggle_collect` | Collect: what the song needs and whether it's here, and copying the song or the set with its recordings for another computer. | changes |  | 1.59 |
| `toggle_players` | Who sits where tonight, and how finely each player's click goes. | changes |  | 1.60 |
| `toggle_clips` | The song's clips, a row a scene, launched on the beat: beside the arrangement. | changes |  | 1.74 |
| `toggle_keyboard` | The keyboard: keys, chords or a kit's pads, played on the selected track from the screen or the computer's own keys. | changes |  | 1.71 |
| `toggle_show_buttons` | The buttons a show is run from: learned from any controller or pedal, and how each is pressed. | changes |  | 1.61 |
| `toggle_show` | The Show page: the set checked and locked for its show, the show recorded, and how the last one went. | changes |  | 1.56 |
| `toggle_takes_panel` | The takes: each pass recorded, to hear, keep or take away. | changes |  | 1.55 |
| `toggle_overview` | The whole song as a strip over the lanes. | changes |  | 1.39 |
| `toggle_envelope_manager` | The envelope manager: everything the song can automate, by track, send and effect (REAPER's). | changes |  | 1.25 |
| `toggle_clean_up` | Clean Up: silence, breaths, timing and levels of the selected parts (E). | changes |  | 1.0 |
| `toggle_no_hit_markers` | The drum markers with no hit under them, listed: each put on its hit, taken out or kept. | changes |  | 1.0 |
| `toggle_mix_check` | Mix Check: what in the mix is silent, doubled, left over or wrongly routed, listed with why. | changes |  | 1.84 |
| `toggle_routing_matrix` | The routing matrix: every track against where its sound goes (REAPER's). | changes |  | 1.0 |
| `open_settings` | Settings, on the page it last showed (⌘,; REAPER's Preferences, 40016). | changes |  | 1.0 |
| `open_audio_settings` | Settings on its Audio page (⌘⇧,; REAPER's audio device settings). | changes |  | 1.0 |
| `show_start_here` | The card a first run shows (sound, a song, old settings), again. | changes |  | 1.72 |
| `open_example_song` | Make the example song and open it. | changes |  | 1.72 |
| `bring_old_settings` | Old Studio's own settings (its sound card and keys) read and taken up here. | changes |  | 1.72 |
| `open_render` | The Render window, on its setup (⌘⌥R; REAPER's Render to file, 40015). | changes |  | 1.0 |
| `insert_media` | Insert media from the browser at the edit cursor. | changes |  | 1.0 |
| `print_path` | Choose the live or printed path for the selected track. | changes |  | 1.0 |
| `mix_versions` | Open the mix versions for comparison or recall. | changes |  | 1.0 |
| `open_steps` | List what was done to the song and by whom, to go back or revert a step. | changes |  | 1.31 |
| `compare_inserts` | Compare insert settings on the selected strip. | changes |  | 1.0 |
| `spill_mixer` | Focus the mixer on the selected group of tracks. | changes |  | 1.0 |
| `master_history` | Show the master loudness history. | changes |  | 1.0 |
| `align_tracks` | Align the selected microphone tracks by their attacks. | changes |  | 1.0 |
| `new_project` | A new empty project, in a window with Home (⌘N; 40023). | changes |  | 1.0 |
| `open_project` | The list of projects to open (⌘O; 40025). | changes |  | 1.0 |
| `bring_in_copy` | Another copy of the song, chosen from the folders: what it would change here is shown before it's brought in. | changes |  | 1.67 |
| `toggle_lights_manual` | Ignition: the lights to manual, or back in sync with the show (⌘⇧L). | changes |  | 1.0 |
| `toggle_action_list` | The Action List: every action and its keys, and the mouse map (`?`; REAPER's Actions window, 40605). | changes |  | 1.0 |
| `midi_select_all` | The MIDI editor's: every note of the item open in it selected (REAPER's MIDI editor 40003). | changes |  | 1.0 |
| `midi_invert_selection` | Every note that wasn't selected, and none that was (40501). | changes |  | 1.0 |
| `midi_select_none` | No note selected (40214). | changes |  | 1.0 |
| `midi_delete_notes` | The selected notes gone (40667). | destroys |  | 1.0 |
| `midi_transpose_notes` | The selected notes `semitones` up (down below zero; 40177, 40178, an octave 40179, 40180). | changes | `semitones` | 1.0 |
| `midi_nudge_notes` | The selected notes `cells` grid cells later (earlier below zero), never before the item's start (40183, 40184). | changes | `cells` | 1.0 |
| `midi_duplicate_notes` | The selected notes copied to right after themselves, a grid cell on at least (40883). | changes |  | 1.0 |
| `midi_quantize_notes` | The selected notes' starts on the grid (40469). | changes |  | 1.0 |
| `midi_mute_notes` | The selected notes muted, or unmuted when every one is (40055). | changes |  | 1.0 |
| `midi_spell_sharps` | The selected notes written with sharps, with flats, or as the key's rule writes them. | changes |  | 1.0 |
| `midi_spell_flats` | The selected notes written with flats. | changes |  | 1.0 |
| `midi_spell_by_rule` | The selected notes written as the key's rule writes them. | changes |  | 1.0 |
| `midi_apply_panel` | The MIDI editor's open panel does what it shows: its edit made, or its filter's notes selected. | changes |  | 1.34 |
| `midi_move_cursor` | The MIDI editor's edit cursor `by` steps on (back below zero): where the next note is written, and with `extend` what it passes selected. | changes | `by`, `extend`, `to` | 1.40 |
| `midi_insert_note` | A note at the edit cursor, a grid cell long, and the cursor after it. | changes |  | 1.40 |
| `midi_tie_notes` | The notes that end at the edit cursor a grid cell longer, and the cursor after them: step input's tie. | changes |  | 1.63 |
| `midi_hear_notes` | Hear the notes selected in the MIDI editor, or those under its cursor. | changes |  | 1.42 |
| `midi_lengthen_notes` | The selected notes `cells` grid cells longer (shorter below zero). | changes | `cells` | 1.40 |
| `midi_change_velocity` | The selected notes `by` louder (softer below zero), kept inside 1 to 127. | changes | `by` | 1.40 |
| `midi_edit_inline` | The selected MIDI item edited where it lies in the arrangement, or no longer (REAPER's inline editor). | changes |  | 1.43 |

## transport

| action | does | effect | takes | since |
|---|---|---|---|---|
| `play` | Start playback from where the playhead is. | changes |  | 1.0 |
| `stop` | Stop playback and stay where the playhead is. | changes |  | 1.0 |
| `seek` | Move the playhead, in seconds from the start of the timeline. | changes | `seconds` | 1.0 |
| `seek_now` | Move the playhead there at once, with no fade: a set handing over to its next song, which starts on its exact sample. | changes | `seconds` | 1.0 |
| `locate_on_block` | Move the playhead to `seconds` on the first frame of the first block starting at or after frame `from` of the engine's clock, with no fade (stopped, at once): a setlist's song coming in, its graph changing on the same block. | changes | `from`, `seconds` | 1.0 |
| `locate_at` | Be at `seconds` on frame `at` of the engine's clock (stopped, at once): a jump that lands on a bar line. | changes | `at`, `seconds` | 1.45 |
| `stop_at` | Stop on frame `at` of the engine's clock, on whatever is there. | changes | `at` | 1.45 |
| `set_play_rate_at` | Play at `rate` from frame `at` of the engine's clock (stopped, at once): a tempo nudged on a bar line. | changes | `at`, `rate` | 1.47 |
| `cancel_seek` | Take back a seek that hasn't landed: playback goes on from where it is (sent before the seek is applied, it never happens; during its fade, the old place plays on). | changes |  | 1.0 |
| `set_tempo` | Set the tempo, in beats per minute (20 to 400). | changes | `bpm` | 1.0 |
| `set_loop_range` | Set the stretch to loop, in seconds from the start (at least 10 ms long). | changes | `end`, `start` | 1.0 |
| `set_looping` | Turn looping on or off. | changes | `on` | 1.0 |
| `set_metronome` | Turn the metronome's click on or off. | changes | `on` | 1.0 |
| `set_meter` | Set the time signature: `numerator` beats (1 to 64) of `1 / denominator` notes (1, 2, 4… 64) to a bar. | changes | `denominator`, `numerator` | 1.0 |
| `set_play_rate` | Play faster or slower, 0.25 to 4 times: 1 is as recorded. | changes | `rate` | 1.0 |
| `set_play_preserve_pitch` | Whether recordings keep their pitch when played faster or slower. | changes | `on` | 1.51 |

## track

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_track` | Add a track at the bottom (in its folder, if it names one). | changes | `track` | 1.0 |
| `remove_track` | Remove a track. | destroys | `id` | 1.0 |
| `rename_track` | Rename a track. | changes | `id`, `name` | 1.0 |
| `move_track` | Move a track to position `to` from the top (0 is first), in a folder or none. | changes | `id`, `parent`?, `to` | 1.0 |
| `set_track_edit_lock` | Protect all items on this track, independently of the volume lock. | changes | `id`, `locked` | 1.0 |
| `set_track_type` | Say what a track is for, or leave it to what it holds (none). | changes | `id`, `kind`? | 1.0 |
| `set_height` | Draw a track `height` pixels tall (at a rows' zoom of 1), or the look's height (none). | changes | `height`?, `id` | 1.0 |

## item

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_item` | Add an item, of any kind, to a track. | changes | `item` | 1.0 |
| `remove_item` | Remove an item. | destroys | `id` | 1.0 |
| `move_item` | Move an item to a track and a position, in seconds: that one item. | changes | `id`, `position`, `track` | 1.0 |
| `place_item` | Put an item on a track at a position, in seconds, crossfaded with each item it then overlaps there: what dragging it does. | changes | `copy`?, `id`, `position`, `track` | 1.0 |
| `trim_item` | Move an item's edges to `start` and `end`, in seconds; its content stays where it was on the timeline. | changes | `end`, `id`, `start` | 1.0 |
| `split_item` | Cut an item in two at `at` seconds, outside its fades. | changes | `at`, `id`, `new_id` | 1.0 |
| `set_rate` | Set how fast an item plays (1 as recorded); its length changes to keep its content. | changes | `id`, `rate` | 1.0 |
| `set_fades` | Set an item's fade in and fade out, in seconds. | changes | `fade_in`, `fade_out`, `id` | 1.0 |
| `set_item_mute` | Mute or unmute an item. | changes | `id`, `muted` | 1.0 |
| `set_item_data` | Replace an item's kind-specific fields. | changes | `data`, `id` | 1.0 |
| `set_fade_shape` | Set the shape of an item's fade in or out, and how it bends (−1 to 1). | changes | `curve`, `end`, `id`, `shape` | 1.0 |
| `slip_item` | Slide an item's content under its edges by `by` seconds of the timeline: later content shows when `by` is positive. | changes | `by`, `id` | 1.0 |
| `set_item_offset` | Set where an item's content starts: `offset` seconds into it; the item stays where it is (what `slip_item` does by an amount, to a place). | changes | `id`, `offset` | 1.0 |
| `set_item_timebase` | Set an item's own timebase, or `null` to use its track's. | changes | `id`, `timebase`? | 1.0 |
| `set_item_ruler` | Set what an item's content is measured in: seconds, the project's beats, or its own tempo and meter. | changes | `id`, `ruler` | 1.0 |
| `set_snap_offset` | Set where an item snaps, in seconds from its start. | changes | `id`, `seconds` | 1.0 |
| `set_item_lock` | Lock or unlock an item: a locked item can't be moved, trimmed, split, slipped or retimed. | changes | `id`, `locked` | 1.0 |
| `set_item_group` | Put an item in a group (edited together), or `null` for none. | changes | `group`?, `id` | 1.0 |
| `set_loop_source` | Loop an item's content when it runs out, or not. | changes | `id`, `looped` | 1.0 |
| `set_reverse` | Play an item's content backwards, or forwards. | changes | `id`, `reversed` | 1.0 |
| `set_pitch` | Shift an item's pitch, in semitones (−48 to 48). | changes | `id`, `semitones` | 1.0 |
| `set_preserve_pitch` | Whether a rate other than 1 keeps an item's pitch. | changes | `id`, `preserve` | 1.0 |
| `add_stretch_marker` | Add a stretch marker to an item; markers stay in order of position and of source. | changes | `id`, `marker` | 1.0 |
| `set_stretch_marker` | Move an item's stretch marker `index` (in order of position) or change its slope. | changes | `id`, `index`, `marker` | 1.0 |
| `remove_stretch_marker` | Remove an item's stretch marker `index`. | changes | `id`, `index` | 1.0 |
| `set_item_color` | Colour an item (`0xRRGGBB`), or `null` for its track's colour. | changes | `color`?, `id` | 1.0 |
| `rename_item` | Give this item a display name. | changes | `id`, `name` | 1.0 |
| `set_item_notes` | Write notes on an item. | changes | `id`, `notes` | 1.0 |
| `set_item_lane` | Put an item on one of its track's lanes, or on none. | changes | `id`, `lane`? | 1.0 |
| `set_take` | Set a take's own content and marks (by its lane), replacing any it had. | changes | `id`, `take` | 1.0 |
| `clear_take` | Forget a take's own content: its lane plays the item's own again. | destroys | `id`, `lane` | 1.0 |
| `rate_take` | Rate a take, or clear its rating. | changes | `id`, `lane`, `rating`? | 1.0 |
| `add_take_marker` | Put a marker on a take's content. | changes | `id`, `lane`, `marker` | 1.0 |
| `move_take_marker` | Move a take marker to `at` seconds into the content. | changes | `at`, `id`, `lane`, `marker` | 1.0 |
| `remove_take_marker` | Take a marker out of a take. | changes | `id`, `lane`, `marker` | 1.0 |

## tempo

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_tempo_at` | Set the tempo at `at` seconds: the point there changes, or at the start the song's own tempo does, or a step is added there. | changes | `at`, `bpm` | 1.0 |
| `add_tempo_point` | Add a tempo change. | changes | `point` | 1.0 |
| `remove_tempo_point` | Take away the `index`th change (from 0, in time order). | changes | `index` | 1.0 |
| `move_tempo_point` | Move the `index`th change to `at` seconds. | changes | `at`, `index` | 1.0 |
| `set_point_tempo` | Set the `index`th change's tempo. | changes | `bpm`, `index` | 1.0 |
| `set_point_signature` | Set or clear the meter the `index`th change starts. | changes | `index`, `signature`? | 1.0 |
| `set_point_shape` | Set how the tempo goes from the `index`th change to the next. | changes | `index`, `shape`, `tension`? | 1.0 |
| `set_song_tempo` | Set the song's own tempo: what holds before the first change. | changes | `bpm` | 1.0 |
| `set_song_signature` | Set the song's own meter. | changes | `signature` | 1.0 |
| `replace_tempo_map` | Replace the whole map: the song's tempo and meter, and every change. | changes | `bpm`, `points`?, `signature` | 1.0 |

## marker

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_marker` | Add a marker. | changes | `marker` | 1.0 |
| `remove_marker` | Remove a marker. | changes | `id` | 1.0 |
| `move_marker` | Move a marker to `at` seconds. | changes | `at`, `id` | 1.0 |
| `rename_marker` | Rename a marker. | changes | `id`, `name` | 1.0 |
| `set_marker_color` | Colour a marker `0xRRGGBB`, or give it the ruler's colour. | changes | `color`?, `id` | 1.0 |
| `set_marker_lane` | Put a marker on a ruler lane, or the first. | changes | `id`, `lane`? | 1.0 |
| `set_marker_number` | Give a marker the number it shows (REAPER's marker index), or none. | changes | `id`, `number`? | 1.0 |
| `add_region` | Add a region. | changes | `region` | 1.0 |
| `remove_region` | Remove a region. | changes | `id` | 1.0 |
| `set_region_bounds` | Set where a region starts and ends, in seconds. | changes | `end`, `id`, `start` | 1.0 |
| `rename_region` | Rename a region. | changes | `id`, `name` | 1.0 |
| `set_region_color` | Colour a region `0xRRGGBB`, or give it the ruler's colour. | changes | `color`?, `id` | 1.0 |
| `set_region_lane` | Put a region on a ruler lane, or the first. | changes | `id`, `lane`? | 1.0 |
| `set_region_number` | Give a region the number it shows, or none. | changes | `id`, `number`? | 1.0 |
| `name_ruler_lane` | Name a ruler lane (from 0); an empty name unnames it. | changes | `lane`, `name` | 1.0 |

## routing

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_send` | Add a send: to a track (refused if it would feed back) or to hardware. | changes | `send` | 1.0 |
| `remove_send` | Take a send off. | changes | `id` | 1.0 |
| `set_send_route` | Send from another track, or to another place, its level, pan and the rest kept. | changes | `from`, `id`, `to` | 1.0 |
| `set_send_level` | Set a send's level as a gain: 1 unchanged, 0 silent, at most 4. | changes | `gain`, `id` | 1.0 |
| `set_send_pan` | Set a send's pan: −1 hard left, 0 middle, 1 hard right. | changes | `id`, `pan` | 1.0 |
| `set_send_mute` | Mute a send, or let it through. | changes | `id`, `muted` | 1.0 |
| `set_send_mono` | Sum a send to mono, or not. | changes | `id`, `mono` | 1.0 |
| `set_send_polarity` | Invert a send's polarity, or not. | changes | `id`, `inverted` | 1.0 |
| `set_send_tap` | Where a send takes its sound: post-fader, pre-fader (post-FX) or pre-FX. | changes | `id`, `tap` | 1.0 |
| `set_send_output` | Whether a send is its track's way out (what its output button says), not one beside it. | changes | `id`, `output` | 1.13 |
| `set_send_channels` | The channels a send takes (none: MIDI only), and those it lands on (left as they are when not given). | changes | `audio`?, `id`, `to`? | 1.0 |
| `set_send_midi` | The MIDI a send carries, or none. | changes | `id`, `midi`? | 1.0 |
| `set_parent_send` | Whether a track goes to its folder (or the master) as well as its sends. | changes | `on`, `track` | 1.0 |
| `set_ears_only` | Only the players may hear this track (a click, a count, a guide), or anyone. | changes | `on`, `track` | 1.46 |
| `set_output_audience` | Who hears these outputs of the sound card: the room (`house`, as every output is until it's said) or the players alone (`ears`). | changes | `audience`, `outputs` | 1.46 |

## mixer

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_volume` | Set a strip's volume as a gain: 1 unchanged, 0 silent, at most 4. | changes | `gain`, `id` | 1.0 |
| `set_volume_locked` | Lock or unlock a fader. | changes | `id`, `level`?, `locked` | 1.0 |
| `set_pan` | Set a strip's pan: −1 hard left, 0 middle, 1 hard right. | changes | `id`, `pan` | 1.0 |
| `set_mute` | Mute or unmute a strip. | changes | `id`, `muted` | 1.0 |
| `set_polarity` | Invert a strip's polarity, or not. | changes | `id`, `inverted` | 1.0 |
| `set_solo` | Solo or unsolo a track. | changes | `id`, `soloed` | 1.0 |
| `solo_only` | Solo one track and unsolo every other. | changes | `id` | 1.0 |
| `clear_solo` | Unsolo every track. | changes |  | 1.0 |
| `mute_all` | Mute, or unmute, every track (not the master). | changes | `muted` | 1.0 |
| `set_record_arm` | Arm a track to record, or disarm it. | changes | `armed`, `id` | 1.0 |
| `arm_all` | Arm every track that records, one with no input on the first; or disarm every track. | changes | `armed` | 1.55 |
| `set_monitoring` | How an armed track hears its input: off, on, or auto (not while playing). | changes | `id`, `monitoring` | 1.0 |
| `set_record` | Whether an armed track writes its input when the project records, or only plays through it. | changes | `id`, `record` | 1.0 |
| `set_input` | What a track records from, or nothing. | changes | `id`, `input`?, `port`? | 1.0 |
| `set_midi_output` | Where a track's MIDI goes out, or nowhere. | changes | `id`, `output`?, `port`? | 1.0 |
| `set_width` | Set a strip's stereo width: −1 sides swapped, 0 mono, 1 as it is. | changes | `id`, `width` | 1.0 |
| `set_trim` | Set a track's input trim, dB, −24 to 24: a gain on what the track plays and records, before its chain. | changes | `db`, `id` | 1.0 |
| `set_pan_mode` | Give a strip its own pan mode, or (none) the project's. | changes | `id`, `mode`? | 1.0 |
| `set_pan_law` | Give a strip its own pan law (the gain at the centre, 0.25 to 2), or (none) the project's. | changes | `id`, `law`? | 1.0 |
| `set_dual_pan` | Set a strip's two pans for dual pan, each −1 to 1. | changes | `id`, `left`, `right` | 1.0 |
| `set_solo_safe` | Make a track solo-safe (never silenced by another's solo), or not. | changes | `id`, `safe` | 1.0 |
| `set_parent_offset` | Which channel of its parent a track's parent send lands on. | changes | `id`, `offset` | 1.0 |
| `set_default_panning` | The pan mode and law of every strip without its own. | changes | `law`, `mode` | 1.0 |
| `set_solo_mode` | Solo in place, or ignoring routing. | changes | `mode` | 1.0 |
| `set_exclusive_solo` | Whether soloing a track unsolos every other. | changes | `on` | 1.0 |
| `set_color` | A track's colour (`0xRRGGBB`), or none. | changes | `color`?, `id` | 1.0 |
| `set_icon` | A track's icon, or none. | changes | `icon`?, `id` | 1.0 |
| `set_shown_in_arrangement` | A track shown in the arrangement (its panel and lanes), or left out of it: REAPER's "show in TCP". | changes | `id`, `shown` | 1.0 |
| `set_shown_in_mixer` | A track shown in the mixer, or left out of it: REAPER's "show in mixer". | changes | `id`, `shown` | 1.0 |
| `set_notes` | A track's notes, or none (empty text is none). | changes | `id`, `notes`? | 1.0 |
| `set_master_outputs` | Where the master goes: its hardware outputs, each with its gain and mute. | changes | `outputs` | 1.0 |
| `set_track_views` | Store the named layouts with the song. | changes | `views` | 1.0 |
| `set_reference` | The track the mix is compared with, or (none) the song's own reference tracks. | changes | `track`? | 1.0 |

## automation

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_envelope` | Add an envelope on a target that has none. | changes | `envelope` | 1.0 |
| `remove_envelope` | Remove an envelope and its points. | changes | `id` | 1.0 |
| `set_envelope_mode` | The old per-envelope mode, kept for one release: `off` bypasses the envelope; any other mode un-bypasses it and sets its track's mode (refused for an envelope no track's mode reads by itself: use `set_track_mode`). | changes | `id`, `mode` | 1.0 |
| `set_track_mode` | Set how every envelope a track (or the master) owns plays and writes. | changes | `mode`, `owner` | 1.0 |
| `set_automation_follows_items` | Carry track automation with moves, copies, ripple and section edits. | changes | `on` | 1.22 |
| `set_envelope_bypassed` | Keep an envelope but don't play it, or play it again. | changes | `bypassed`, `id` | 1.0 |
| `set_envelope_placement` | Draw an envelope in its own lane or over the media. | changes | `id`, `placement` | 1.0 |
| `set_default_shape` | The shape new points on an envelope take. | changes | `id`, `shape` | 1.0 |
| `set_envelope_scaling` | How a volume envelope's points are joined: in amplitude or along the fader. | changes | `id`, `scaling` | 1.0 |
| `set_envelope_colour` | Give an envelope's lane a colour (`0xRRGGBB`), or the parameter's. | changes | `colour`?, `id` | 1.0 |
| `set_envelope_order` | Set where an envelope's lane sits among its track's (lower first; ties by id). | changes | `id`, `order` | 1.0 |
| `set_envelope_time` | Count an envelope's points in seconds or beats from now on; their times are converted through `tempo` (the project's map), so the curve is where it was. | changes | `id`, `tempo`, `time` | 1.0 |
| `remap_envelope` | Point an envelope at another parameter, its points kept (they must be in the new one's range). | changes | `id`, `to` | 1.0 |
| `show_envelope` | Show an envelope in a lane of its own, or hide it. | changes | `id`, `visible` | 1.0 |
| `set_envelope_armed` | Arm an envelope to be written, or disarm it. | changes | `armed`, `id` | 1.0 |
| `set_lane_height` | Set an envelope lane's height in pixels, or let it take the default. | changes | `height`?, `id` | 1.0 |
| `add_point` | Add a point, after any already at its time. | changes | `id`, `point` | 1.0 |
| `place_point` | Put a point in under an id of the caller's (what a `.session` import or a merge does, so ids survive), after any already at its time. | changes | `id`, `point`, `point_id` | 1.0 |
| `move_point` | Move the point `point` (its time, value, shape, tension); it keeps its id and may pass its neighbours. | changes | `id`, `point`, `to` | 1.0 |
| `delete_point` | Delete the point `point`. | destroys | `id`, `point` | 1.0 |
| `remove_point` | Remove the `index`th point (from 0, in time order). | changes | `id`, `index` | 1.0 |
| `set_point` | Replace the `index`th point; it keeps its id and may move in the order. | changes | `id`, `index`, `point` | 1.0 |
| `write_points` | Write points in time order, replacing what was between the first and the last. | changes | `id`, `points` | 1.0 |
| `move_points` | Move selected points by a time and a value (in the parameter's space: dB on a strip's gain); each passes its neighbours. | changes | `by_time`, `by_value`, `set` | 1.0 |
| `stretch_points` | Map selected points' times from `span` onto `to`. | changes | `set`, `span`, `to` | 1.0 |
| `scale_points` | Scale selected values by `factor` about `pivot` (in the parameter's space). | changes | `factor`, `pivot`, `set` | 1.0 |
| `offset_points` | Offset selected values by `by` (dB on a strip's gain). | changes | `by`, `set` | 1.0 |
| `compress_points` | Compress selected values towards `pivot` by `ratio`. | changes | `pivot`, `ratio`, `set` | 1.0 |
| `tilt_points` | Tilt selected values: `left_by` at the first, `right_by` at the last. | changes | `left_by`, `right_by`, `set` | 1.0 |
| `set_shapes` | Give selected points' segments a shape (and a tension). | changes | `set`, `shape`, `tension`? | 1.0 |
| `ramp_between` | One segment from `from` to `to` in `shape`; what lay between goes. | destroys | `from`, `id`, `shape`, `to` | 1.0 |
| `thin_points` | Drop the points (these, or those in `span`, or all) the curve can lose and stay within `tolerance` (in the parameter's space). | destroys | `id`, `ids`?, `span`?, `tolerance` | 1.0 |
| `smooth_span` | Take the wobble out of the curve in `span`: each value averaged with those up to `reach` before and after it. | destroys | `id`, `reach`, `span` | 1.24 |
| `shift_span` | Move every point after `from` by `by` (a ripple; the curve up to `from` unchanged). | changes | `by`, `from`, `id` | 1.0 |
| `cut_span` | Delete what lies in `span` (the curve outside unchanged); with `close`, pull what follows back by its length. | destroys | `close`, `id`, `span` | 1.0 |
| `copy_span` | Copy `span` of one envelope onto the parameter at `to`, starting at `at`, replacing what was there; the envelope is made (as `new_id`) when `to` has none. | changes | `at`, `convert`, `from`, `new_id`, `span`, `to` | 1.0 |
| `paste_span` | Lay `points` (times from 0, in order) into an envelope at `at`; with `replace`, what was under them goes. | changes | `at`, `id`, `points`, `replace` | 1.0 |
| `clear_envelope` | Delete every point of an envelope (the envelope stays). | destroys | `id` | 1.0 |
| `write_authored` | Points written by `author` (a leveler, a plug-in, an agent) over the span they cover, replacing what's there; with `keep_user_edits`, the user's own points there stay and shape their stretches. | changes | `author`, `id`, `keep_user_edits`?, `points` | 1.0 |
| `set_over` | "Only here": parameters with a value of their own over some parts of the song, and as they are everywhere else. | changes | `rides` | 1.0 |
| `automate_by_section` | A parameter set section by section: up in every chorus, down where it's quiet. | changes | `by_section` | 1.34 |
| `bake_modulation` | Write what modulation makes of an effect's parameter from `from` to `to` (seconds) into its envelope, and switch those routes off: it plays the same there, as points. | changes | `address`, `around`?, `from`, `to` | 1.41 |
| `carry_automation` | Values set over parts of the song (`set_over`) somewhere else in it, as when their sections are moved: every part of each ride, where it is now. | changes | `rides` | 1.28 |
| `show_envelopes` | Show or hide every envelope `filter` takes. | changes | `filter`, `visible` | 1.0 |
| `arm_envelopes` | Arm or disarm every envelope `filter` takes. | changes | `armed`, `filter` | 1.0 |
| `bypass_envelopes` | Bypass or play every envelope `filter` takes. | changes | `bypassed`, `filter` | 1.0 |
| `remove_empty_envelopes` | Remove every envelope with no points (on `holder`, or anywhere). | destroys | `holder`? | 1.0 |
| `automate` | Automate a parameter: its envelope made (as `new_id`) when it has none, shown and armed (what a parameter's menu and "show last touched" do). | changes | `address`, `new_id` | 1.0 |
| `unautomate` | Stop automating a parameter: its envelope removed; refused while it has points unless `force`. | destroys | `address`, `force`? | 1.0 |
| `clear_authored` | Delete the points `author` wrote (the leveler's, a plug-in's). | destroys | `author`, `id` | 1.0 |
| `clear_points` | Delete the points from `from` to `to` (all of them when not given). | changes | `from`?, `id`, `to`? | 1.0 |

## comping

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_lane` | Add a lane at place `at` (0 is the top; the bottom when not given). | changes | `at`?, `lane`, `owner` | 1.0 |
| `remove_lane` | Remove a lane. | destroys | `id`, `owner` | 1.0 |
| `rename_lane` | Rename a lane. | changes | `id`, `name`, `owner` | 1.0 |
| `move_lane` | Move a lane to place `to` (0 is the top). | changes | `id`, `owner`, `to` | 1.0 |
| `move_comp` | Move a comp to place `to` in the list (0 is first). | changes | `id`, `owner`, `to` | 1.0 |
| `set_record_lane` | The lane new recordings land on, or none. | changes | `lane`?, `owner` | 1.0 |
| `play_lane` | Let one lane sound throughout: choose a take. | changes | `lane`, `owner` | 1.0 |
| `audition_lane` | Hear one lane instead of what's chosen, to compare (none: what's chosen again). | changes | `lane`?, `owner` | 1.7 |
| `play_next_lane` | Choose the next lane down (or, `back`, up), round the end. | changes | `back`?, `owner` | 1.0 |
| `create_comp` | Make an empty comp and choose it. | changes | `id`, `name`, `owner` | 1.0 |
| `duplicate_comp` | Copy a comp under a new id and name, and choose the copy. | changes | `id`, `name`, `new_id`, `owner` | 1.0 |
| `rename_comp` | Rename a comp. | changes | `id`, `name`, `owner` | 1.0 |
| `delete_comp` | Delete a comp; if it was chosen, nothing is. | destroys | `id`, `owner` | 1.0 |
| `set_active_comp` | Choose a comp, or (none) nothing. | changes | `id`?, `owner` | 1.0 |
| `add_comp_area` | Swipe a range on a lane: it replaces whatever the comp had there. | changes | `area`, `comp`, `owner` | 1.0 |
| `move_comp_area_edge` | Move an area's start or end; a neighbour sharing that edge moves with it. | changes | `comp`, `edge`, `index`, `owner`, `to` | 1.0 |
| `set_comp_area_lane` | Take an area from another lane. | changes | `comp`, `index`, `lane`, `owner` | 1.0 |
| `swap_comp_area` | Quick-swap: take an area from the next lane down (or, `back`, up), round the end, its edges and fades kept. | changes | `back`?, `comp`, `index`, `owner` | 1.0 |
| `split_comp_area` | Cut an area in two at `at`. | changes | `at`, `comp`, `index`, `owner` | 1.0 |
| `join_comp_areas` | Join area `index` with the next: they must touch and share a lane. | changes | `comp`, `index`, `owner` | 1.0 |
| `remove_comp_area` | Take area `index` (from 0, in time order) out of a comp: nothing plays there. | changes | `comp`, `index`, `owner` | 1.0 |
| `set_comp_area_fades` | Set an area's crossfade lengths. | changes | `comp`, `fade_in`, `fade_out`, `index`, `owner` | 1.0 |
| `clear_comp` | Take every area out of a comp. | changes | `id`, `owner` | 1.0 |
| `comp_whole_lane` | Make a comp one lane from `start` to `end` (the owner's extent). | changes | `comp`, `end`, `lane`, `owner`, `start` | 1.0 |

## takes

| action | does | effect | takes | since |
|---|---|---|---|---|
| `explode_takes` | Put each of an item's takes on a lane of its own on the track: the item keeps the first take, `new_ids` name the others in lane order. | changes | `item`, `new_ids` | 1.0 |
| `implode_takes` | Make items lying exactly over each other on different lanes of one track the takes of the first: their lanes leave the track and become the item's, the others go. | changes | `items` | 1.0 |

## recording

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_record_mode` | How recording starts and stops: freely, or by a punch or loop range. | changes | `mode` | 1.0 |
| `set_take_lane_policy` | Which lane a new take lands on. | changes | `policy` | 1.0 |
| `set_pre_roll` | The pre-roll, in measures (0 is none, and turns it off). | changes | `measures` | 1.0 |
| `double_pre_roll` | The pre-roll twice as long. | changes |  | 1.0 |
| `halve_pre_roll` | The pre-roll half as long. | changes |  | 1.0 |
| `set_pre_roll_on` | The pre-roll played before recording, or not. | changes | `on` | 1.0 |
| `set_count_in` | Count in before recording, or don't. | changes | `on` | 1.0 |
| `set_post_roll` | The post-roll, in measures (0 is none, and turns it off). | changes | `measures` | 1.0 |
| `set_post_roll_on` | Playback run on past a punch's end by the post-roll and then stopped, or not. | changes | `on` | 1.0 |
| `set_record_offset` | The correction set by hand, in frames. | changes | `frames` | 1.0 |
| `set_midi_merge` | Where MIDI goes as it's recorded: a new take, or into the item playing there. | changes | `merge` | 1.63 |
| `set_input_quantize` | The grid MIDI is recorded to, each note keeping when it was played (`midi_item.restore_played` puts it back); none: as it's played. | changes | `quantize`? | 1.63 |
| `set_click_when` | When the metronome clicks round a recording: always, only the bar counted in, only the pre-roll, or only while recording. | changes | `when` | 1.55 |

## group

| action | does | effect | takes | since |
|---|---|---|---|---|
| `create_group` | Make a group in an empty slot (1 to 128), linking `linked` (none given: every family but the VCA). | changes | `id`, `linked`?, `name`? | 1.0 |
| `delete_group` | Take a group away; its tracks stay. | destroys | `id` | 1.0 |
| `rename_group` | Rename a group. | changes | `id`, `name` | 1.0 |
| `set_group_enabled` | Let a group gang, or not. | changes | `enabled`, `id` | 1.0 |
| `set_linked` | The parameters a group links. | changes | `id`, `linked` | 1.0 |
| `add_member` | Add a track to a group with one role in every linked family. | changes | `id`, `role`, `track` | 1.0 |
| `remove_member` | Take a track out of a group. | changes | `id`, `track` | 1.0 |
| `set_member_role` | A member's role: in every linked family (`family` none), or in one (`role` none takes it out of that family). | changes | `family`?, `id`, `role`?, `track` | 1.0 |
| `set_modifier` | Switch one of a member's modifiers. | changes | `id`, `modifier`, `on`, `track` | 1.0 |
| `assign_vca` | Make a track a VCA lead (`lead`) or follower in a group, linking the VCA there. | changes | `id`, `lead`, `track` | 1.0 |
| `unassign_vca` | Take a track out of a group's VCA. | changes | `id`, `track` | 1.0 |
| `set_ganging` | Whether moving a grouped control moves its group. | changes | `on` | 1.0 |
| `put_group` | Put a whole group in a slot, replacing what's there: what a project is built or imported with. | changes | `group`, `id` | 1.0 |

## mix_snapshot

| action | does | effect | takes | since |
|---|---|---|---|---|
| `take_snapshot` | Keep the mix as it stands: `scope`'s tracks (each with what's inside it) or everything, `only` these categories (none: all). | changes | `id`, `name`, `only`?, `parent`?, `scope`? | 1.0 |
| `recall_snapshot` | Put a snapshot back: its scope, its categories narrowed by `only`. | changes | `id`, `only`?, `scope`? | 1.0 |
| `update_snapshot` | Keep the mix as it stands in a snapshot, same scope and categories. | changes | `id` | 1.0 |
| `rename_snapshot` | Rename a snapshot. | changes | `id`, `name` | 1.0 |
| `delete_snapshot` | Take a snapshot away; the mix stays as it is. | destroys | `id` | 1.0 |
| `move_snapshot` | Move a snapshot to place `to` in the list (0 is first). | changes | `id`, `to` | 1.0 |
| `place_snapshot` | Have the song go to a snapshot by itself at `at` seconds, over `glide` seconds: levels, pans, widths and sends, in playback and in a render. | changes | `at`, `glide`?, `id` | 1.34 |
| `move_placed_snapshot` | The snapshot placed at `at`, at `to` instead, over `glide` seconds (none: as long as it took). | changes | `at`, `glide`?, `to` | 1.34 |
| `remove_placed_snapshot` | Take the place at `at` away; the snapshot stays. | destroys | `at` | 1.34 |
| `compare_snapshot` | Hear a snapshot against the mix as it was; again, back. | changes | `id` | 1.0 |
| `set_recall_safe` | Have no snapshot change `only` of these strips, whether it's recalled, compared or placed in the song; with none, nothing of them is safe any more. | changes | `only`, `strips` | 1.49 |
| `write_snapshot` | Write a snapshot's values into the envelopes of the controls that follow one, from `from` to `to` seconds: levels, pans, widths and sends. | changes | `from`, `id`, `only`?, `scope`?, `to` | 1.49 |
| `keep_snapshot` | Keep a snapshot as it is, at the end of the list: what a project is built or imported with. | changes | `head`?, `id`, `snapshot` | 1.0 |

## editing

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_edit_group` | Make an edit group. | changes | `group` | 1.0 |
| `remove_edit_group` | Forget an edit group, its events and zones (its tracks and items stay). | destroys | `id` | 1.0 |
| `rename_edit_group` | Rename an edit group. | changes | `id`, `name` | 1.0 |
| `set_group_tracks` | Set which tracks the group cuts as one, and each one's part. | changes | `id`, `tracks` | 1.0 |
| `set_track_lanes` | Record a track's lanes around an edit, or forget them. | changes | `id`, `lanes`?, `track` | 1.0 |
| `set_track_kind` | What a track of the group is in the kit, or nothing. | changes | `id`, `kind`?, `track` | 1.0 |
| `link_group` | Follow a track group's media-edit family, or none. | changes | `id`, `slot`? | 1.0 |
| `set_preset` | Edit the group as another material. | changes | `id`, `preset` | 1.0 |
| `set_settings` | Change edit settings (`reset` first goes back to the preset's). | changes | `id`, `patch`?, `reset`? | 1.0 |
| `set_detect_settings` | Change how events are found: the group's settings, or (`classes` named) each of those classes' own over the group's. | changes | `classes`?, `id`, `patch`?, `reset`? | 1.0 |
| `set_note_map` | Set classes to written note numbers by hand (0 takes one out); `clear` lets go of the hand's map first. | changes | `clear`?, `id`, `set`? | 1.0 |
| `set_plan` | Keep a region plan with the song. | changes | `id`, `steps` | 1.0 |
| `accept_places` | Keep places with no hit of their own (a gap, a slice drawn out) as they are: they aren't listed to be heard again. | changes | `again`?, `id`, `places` | 1.0 |
| `add_event` | Add one event (placed by hand: [`Origin::Manual`] unless said). | changes | `event`, `id` | 1.0 |
| `remove_edit_events` | Forget events: their markers go, their sound stays. | destroys | `id`, `ids` | 1.0 |
| `forget_events` | Forget all that is known of what was recorded in `spans`, of `classes` (all when empty): another recording is there now. | destroys | `classes`?, `id`, `spans` | 1.0 |
| `move_event` | Move an event's recorded time; it becomes hand-placed. | changes | `event`, `id`, `to` | 1.0 |
| `mark_events` | Set what is known about some events. | changes | `id`, `ids`, `mark` | 1.0 |
| `rename_events` | Give events new ids, keeping everything else (old `HITS_RENEW_IDS`). | changes | `id`, `renames` | 1.0 |
| `replace_found` | A detection's result: the found ([`Origin::Auto`]) events of `classes` (all when empty) inside `span` (everywhere when none) replaced by `events`; hand-placed and approved ones kept, and any found event landing on one of those (same class, within 1 ms) dropped. | changes | `classes`?, `events`, `id`, `passes`?, `span`? | 1.0 |
| `set_placed` | Remember (or forget, `None`) where a hand placed events to play. | changes | `id`, `placed` | 1.0 |
| `add_zone` | Add a zone to an edit group. | changes | `id`, `zone` | 1.0 |
| `edit_zone` | Change one thing of a zone. | changes | `change`, `id`, `zone` | 1.0 |
| `remove_zone` | Take a zone out of an edit group. | destroys | `id`, `zone` | 1.0 |
| `replace_found_zones` | What finding found: the [`ZoneOrigin::Auto`] zones of `kind` inside `span` replaced by `zones`, none laid over a decided zone. | changes | `id`, `kind`, `span`?, `zones` | 1.0 |

## fixture

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_type` | Add a type (from a fixture file, GDTF or a hand-written chart). | changes | `fixture_type` | 1.0 |
| `replace_type` | Replace a type with a corrected one, keeping fixtures patched to it. | changes | `fixture_type`, `name` | 1.0 |
| `remove_type` | Remove a type. | destroys | `name` | 1.0 |
| `add_alias` | Let a venue's model string name a type. | changes | `alias`, `name` | 1.0 |

## patch

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_fixture` | Add a fixture to the show, at an address or unpatched. | changes | `address`?, `fixture`, `force`? | 1.0 |
| `add_fixtures` | The console's `10@2.20`: `count` fixtures numbered from `fixture.chan`, addressed back to back from `start`. | changes | `count`, `fixture`, `force`?, `start` | 1.0 |
| `remove_fixture` | Take a fixture out of the show (and out of its groups). | destroys | `chan` | 1.0 |
| `set_addresses` | Put a fixture on the wire at these addresses; none unpatches it and keeps it in the show. | changes | `addresses`, `chan`, `force`? | 1.0 |
| `set_type` | Change a fixture's type or mode, keeping its addresses. | changes | `chan`, `fixture_type`, `force`?, `mode` | 1.0 |
| `renumber_fixture` | Give a fixture another channel number (its groups follow). | changes | `chan`, `to` | 1.0 |
| `set_name` | Name a fixture. | changes | `chan`, `name` | 1.0 |
| `set_label` | Write a fixture's label. | changes | `chan`, `label` | 1.0 |
| `set_gel` | Write the gel in a fixture. | changes | `chan`, `gel` | 1.0 |
| `set_cell` | Make a record one lamp of a fixture patched lamp by lamp (`None`: the whole fixture). | changes | `cell`?, `chan` | 1.0 |
| `set_tags` | Give a fixture these tags, and no others. | changes | `chan`, `tags` | 1.0 |
| `set_placement` | Hang a fixture somewhere in the room, or take it down. | changes | `chan`, `placement`? | 1.0 |
| `add_fixture_group` | Add a group of fixtures. | changes | `group` | 1.0 |
| `set_fixture_group` | Set a group's members, in order. | changes | `chans`, `name` | 1.0 |
| `rename_fixture_group` | Rename a group of fixtures. | changes | `name`, `to` | 1.0 |
| `remove_fixture_group` | Take a group away; its fixtures stay patched. | destroys | `name` | 1.0 |
| `move_fixture_group` | Move a group to `to` in the pool. | changes | `name`, `to` | 1.0 |
| `set_focus_point` | Add a focus point, or move the one with its name. | changes | `point` | 1.0 |
| `remove_focus_point` | Take a focus point away. | destroys | `name` | 1.0 |
| `set_venue` | Name the venue the patch is for. | changes | `venue` | 1.0 |
| `set_bindings` | Bind the profile's roles to this venue's fixtures (its whole binding, as its `profile.json` has it). | changes | `bindings` | 1.0 |

## show

| action | does | effect | takes | since |
|---|---|---|---|---|
| `rename_show` | Name the show. | changes | `name` | 1.0 |
| `set_profile` | The `.ig-profile` it uses. | changes | `profile` | 1.0 |
| `set_show_venue` | The venue it's patched for. | changes | `venue` | 1.0 |
| `add_list` | Add an empty cue list. | changes | `list`, `name` | 1.0 |
| `remove_list` | Take a cue list away, with its cues. | destroys | `list` | 1.0 |
| `rename_list` | Rename a cue list. | changes | `list`, `name` | 1.0 |
| `set_list_playback` | Whether GO after the last cue goes to the first, and where a re-enabled list restarts. | changes | `list`, `restart`, `wrap` | 1.0 |
| `set_triggers` | Replace a list's triggers (positions or sound that fire it), as the file holds them. | changes | `list`, `triggers` | 1.0 |
| `add_cue` | Put a cue at `index` (the end if past it). | changes | `cue`, `index`, `list` | 1.0 |
| `move_cue` | Move a cue to `index`, keeping its number. | changes | `cue`, `index`, `list` | 1.0 |
| `delete_cue` | Take a cue out of its list. | destroys | `cue`, `list` | 1.0 |
| `copy_cue` | Copy a cue to `index` under a new id, numbered for its new place. | changes | `cue`, `index`, `list`, `new_id` | 1.0 |
| `renumber_cues` | Number every cue by its place: 1, 2, 3. | changes | `list` | 1.0 |
| `set_cue_name` | Name a cue. | changes | `cue`, `list`, `name` | 1.0 |
| `set_cue_number` | Number a cue, or leave it without one. | changes | `cue`, `list`, `number`? | 1.0 |
| `set_cue_note` | Write a cue's note. | changes | `cue`, `list`, `note` | 1.0 |
| `set_cue_appearance` | How a cue is drawn in its list, or as any other. | changes | `appearance`?, `cue`, `list` | 1.0 |
| `set_timing` | The fade into the cue, in seconds, and its per-class timing. | changes | `cue`, `fade_secs`, `list`, `timing` | 1.0 |
| `set_trigger` | What takes the cue: GO, a bar, a follow after the previous one, or a sound band. | changes | `cue`, `list`, `trig` | 1.0 |
| `set_position` | Where the cue sits in the song, or nowhere. | changes | `at`?, `cue`, `list` | 1.0 |
| `set_move_in_black` | Whether a cue's lights move to their places while they're dark, before it's taken. | changes | `cue`, `list`, `mib` | 1.0 |
| `set_tracking` | The tracking switches: block, assert, cue-only. | changes | `assert`, `block`, `cue`, `cue_only`, `list` | 1.0 |
| `set_release` | Attributes the cue lets go of. | changes | `cue`, `list`, `release` | 1.0 |
| `set_commands` | The commands a cue runs when it's taken, in place of what they were. | changes | `commands`, `cue`, `list` | 1.0 |
| `set_values` | Replace the cue's direct values. | changes | `cue`, `list`, `values` | 1.0 |
| `record` | Store what the programmer holds into a cue (`None`: a new cue at the end, with `new_id`), carried forward by `mode`. | changes | `cue`?, `list`, `mode`, `new_id`?, `values` | 1.0 |
| `add_part` | Add a part (an effect, a bundle, a look) at the end of a cue's. | changes | `cue`, `list`, `part` | 1.0 |
| `replace_part` | Put another part in place of a cue's part `index` (from 0). | changes | `cue`, `index`, `list`, `part` | 1.0 |
| `remove_part` | Take part `index` (from 0) out of a cue. | destroys | `cue`, `index`, `list` | 1.0 |
| `set_effect_param` | Set one of an effect part's parameters (`depth`, `bars`, `duty`). | changes | `cue`, `index`, `list`, `name`, `value` | 1.0 |
| `replace_cues` | Replace a list's cues with generated ones (from the song map, `light-show-authoring`'s `generate`), keeping the list. | destroys | `cues`, `list` | 1.0 |
| `set_library` | Carry the profile's playable part (and the venue's palettes) in the show: what it names, from now on, wherever it's opened. | changes | `library` | 1.0 |

## lighting_item

| action | does | effect | takes | since |
|---|---|---|---|---|
| `edit_lighting` | Change one lighting item's timeline. | changes | `edit`, `id` | 1.0 |
| `group_clips` | Move `clips` into a new lighting item `new_item`, played by one clip `new_clip` on `lane` in their place (Daslight: a Super Scene made of blocks). | changes | `clips`, `id`, `lane`, `new_clip`, `new_item` | 1.0 |

## recorder

| action | does | effect | takes | since |
|---|---|---|---|---|
| `start_recording` | Record the armed tracks from where the transport is. | changes |  | 1.0 |
| `record_anyway` | Start after confirming less than a minute remains on the drive. | changes |  | 1.0 |
| `stop_recording` | Stop: each armed track's recording becomes a take. | changes |  | 1.0 |
| `restart_recording` | Throw away what's being recorded and record again from where it began: a false start leaves nothing in the song. | destroys |  | 1.55 |
| `toggle_recording` | Start when idle, stop when recording: the record button (old `TRANSPORT_RECORD` with `on` left out). | changes |  | 1.0 |
| `capture_recent` | What was just played, though nothing recorded it, as items: where it was played when the transport ran. | changes | `track`? | 1.63 |

## grouped

| action | does | effect | takes | since |
|---|---|---|---|---|
| `gang` | Do a mixer action to a track and to every track its groups have follow it, as moving its control does. | changes | `grouped` | 1.0 |

## edit

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_up_kit` | Make a folder's tracks an edit group, ready to work on: every track under it read by name (its class, whether it is a trigger), and its lanes set up. | changes | `folder`?, `group` | 1.0 |
| `set_up_lanes` | Give every track a source lane (the comp that plays) and an edit lane holding a copy of it, playing; `reset` copies the source onto the edit lane again. | changes | `group`, `reset`? | 1.0 |
| `mark_kinds` | Mark every track of the group with its kind in the kit, by the template's naming (`kit_kind_of`): one `set_track_kind` each, one undo step. | changes | `group` | 1.0 |
| `detect` | Find every event once, as one id across the group's tracks. | changes | `all_takes`?, `classes`?, `group`, `settings`?, `span`? | 1.0 |
| `add_snapped_event` | Place an event by hand where `at` is recorded (or, `now`, where it plays), snapped to the attack on its first source unless not. | changes | `at`, `class`, `group`, `note`?, `now`?, `snap`? | 1.0 |
| `move_event_marker` | Move an event's marker and nothing of what's heard: to the attack near where it's put on its first source, unless not. | changes | `group`, `id`, `snap`?, `to` | 1.28 |
| `apply` | Write a whole edit in one step, solved at once. | changes | `decisions`?, `group`, `list`? | 1.0 |
| `fix` | Corrections by bar and beat, as one apply. | changes | `fixes`, `group` | 1.0 |
| `plan` | Plan where every event goes (and, `apply`, apply it). | changes | `apply`?, `group`, `settings`?, `where`? | 1.0 |
| `quantize_events` | Cut every track a lead before each event and move them together so each event lands on its target, seams crossfaded. | changes | `group`, `lock`?, `plan`?, `settings`?, `where`? | 1.0 |
| `requantize` | Clear every edit and quantize again (`plan` kept with the song; none: the last). | changes | `group`, `keep_manual`?, `plan`? | 1.0 |
| `revert` | Put a stretch back as recorded, every track. | changes | `group`, `hold`?, `keep_manual`?, `where` | 1.0 |
| `place` | Move events so they play at `to`: the group cut a lead before and moved together, neighbours left, seams crossfaded. | changes | `group`, `ids`, `snap`?, `to` | 1.0 |
| `stretch` | Move an event by stretching the slices either side. | changes | `group`, `id`, `to` | 1.0 |
| `delete` | Take events' sound out: their slice cut out, the slice before drawn on. | destroys | `group`, `ids` | 1.0 |
| `remove_span` | Take a stretch out of some (or every) track's edit lane: cut at both ends, 2 ms fades. | destroys | `group`, `span`, `tracks`? | 1.0 |
| `fill_gaps` | Fill the silences an edit left where the recording sounds, on every track alike: a short one by the slice after reaching back into its ring, a longer one by the ring before it drawn out or played on. | changes | `group`, `where`? | 1.0 |
| `put_back` | Put the clips that were moved since the edit back where it had them (`edit_read.moved_clips` lists them): all of them, or those over `span`, seconds, and those that went `by_ms`, as a stretch in that list says. | changes | `by_ms`?, `group`, `span`? | 1.81 |
| `lock_in_place` | The edit is finished: every track of the group locked, so no drag, nudge, cut or quantize moves anything on it. | changes | `group`, `locked`? | 1.81 |
| `level` | Even each class out toward its median. | changes | `classes`?, `consistency`?, `group`, `range_db`?, `where`?, `whole_song`? | 1.0 |
| `set_strength` | How strong hits play their samples, 1 to 127: `to` a strength, `by` some more or less, `even` them out towards their own drum's middle by a percentage, or back to what was `measured`. | changes | `change`, `classes`?, `group`, `ids`?, `where`? | 1.83 |
| `find_zones` | Propose fill zones where the player leaves the groove. | changes | `group`, `span`? | 1.0 |
| `grid_from_notes` | Propose grid zones where the written part is on a triplet grid. | changes | `group`, `span`? | 1.0 |
| `events_to_notes` | Write the events as MIDI, each class on its note, on `track`. | changes | `classes`?, `group`, `track` | 1.0 |
| `key_from_events` | Where a class's key track heard nothing, make it from its signal tracks' sure events, as MIDI notes (the trigger is MIDI). | changes | `classes`?, `group` | 1.0 |
| `renew_ids` | Give every event its take's own id. | changes | `group` | 1.0 |
| `bench` | Time the pipeline from a stage, `repeat` times; back to the mark after unless `keep`. | changes | `from`, `group`, `keep`?, `list`?, `repeat`? | 1.0 |

## arrange

| action | does | effect | takes | since |
|---|---|---|---|---|
| `split_items` | Split at each of these times. | changes | `at`, `on` | 1.0 |
| `trim_items` | Move the starts, the ends or both to these times; the sound stays where it is. | changes | `end`?, `on`, `start`? | 1.0 |
| `nudge_items` | Move by `by` seconds (earlier below zero), all by the same. | changes | `by`, `on` | 1.0 |
| `slip_items` | Slide the sound under the edges by `by` seconds: later sound when positive. | changes | `by`, `on` | 1.0 |
| `duplicate_items` | Copies right after, `times` over. | changes | `on`, `times`? | 1.0 |
| `copy_items` | Copies starting at `to`, the first track's going to `track` when it's given and the others' as far below it as they were. | changes | `on`, `to`, `track`? | 1.0 |
| `paste_items` | The same, of items given whole: what was cut or copied before. | changes | `items`, `to`, `track`? | 1.0 |
| `remove_items` | Take items out, or the stretch from `from` to `to` of them; with `close`, what's later on those tracks moves up; a stretch is taken out of every lane of them, so takes stay lined up. | destroys | `close`?, `on` | 1.0 |
| `insert_time` | Room of `seconds` made at `at`: items there split, the later moved on. | changes | `at`, `seconds`, `tracks`? | 1.0 |
| `crossfade_items` | Crossfades of `seconds` where one item meets the next; a gap no longer than that is closed by it. | changes | `on`, `seconds`?, `shape`? | 1.0 |
| `fade_items` | Set fades: how long, what shape, how bent (−1 to 1). | changes | `curve`?, `fade_in`?, `fade_out`?, `on`, `shape`? | 1.0 |
| `glue_items` | Print selected audio before track effects, one file per track. | changes | `on` | 1.19 |
| `print_effects` | Print what the tracks' MIDI effects play into their MIDI items, and turn the effects off. | changes | `on` | 1.64 |
| `join_pieces` | Pieces of one recording that still line up made one item again; a gap of up to `across` seconds between them comes back too. | changes | `across`?, `on` | 1.0 |
| `close_gaps` | On each track, each item moved up to the end of the one before it, `gap` seconds between. | changes | `gap`?, `on` | 1.0 |
| `change_gain` | Turn items up or down by `by_db` from where they are. | changes | `by_db`, `on` | 1.0 |
| `set_gain` | Set items' gain in dB (0 as recorded). | changes | `db`, `on` | 1.0 |
| `reverse_items` | Turn items round, or back. | changes | `on` | 1.0 |
| `restore_items` | Found sounds that were turned down, and what was cut between pieces that still line up, put back as recorded. | changes | `across`?, `on` | 1.0 |
| `normalize_items` | Turned up or down until each (or, `together`, the loudest) is at `db`. | changes | `by`?, `db`, `on`, `together`? | 1.0 |
| `split_at_attacks` | Split just before each note or word. | changes | `on`, `sensitivity`? | 1.0 |
| `strip_silence` | The silence between phrases taken out. | changes | `after`?, `before`?, `fade`?, `least_silence`?, `on`, `threshold_db`? | 1.0 |
| `clean_up` | Breaths, clicks and noise between phrases, turned down or taken out. | changes | `breaths`?, `clicks`?, `leave`?, `noise`?, `on`, `sensitivity`? | 1.0 |
| `tighten` | A part's notes moved to the drums, a lead part or the grid. | changes | `leave`?, `method`?, `on`, `sensitivity`?, `strength`?, `to`, `window`? | 1.0 |
| `pin_sound` | A stretch marker at each of these times, nothing moved by it. | changes | `at`, `on` | 1.0 |
| `unpin_sound` | The stretch marker nearest `at` taken out, or with no time all of them. | changes | `at`?, `on` | 1.0 |
| `conform_to_tempo` | The beats of what's played put on the song's beats, stretched between: whole items, all of them alike, so mics stay in phase. | changes | `near`?, `on`, `strength`? | 1.0 |

## arrange_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `preview_edit` | What an edit would do, place by place. | reads | `request` | 1.0 |
| `zero_crossing` | Closest zero crossing in the direction requested, in project seconds. | reads | `at`, `back`?, `tracks` | 1.21 |
| `item_levels` | How loud an item plays as recorded, its own gain and fades left out ([`Levels`]): what a gain would come to. | reads | `item` | 1.33 |
| `next_attack` | The next note or word after `at` on these tracks (`back`: the one before). | reads | `at`, `back`?, `tracks` | 1.0 |

## edit_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `events` | The events (old `HITS_LIST`, `hits_list`). | reads | `filter`?, `group` | 1.0 |
| `explain` | What the detector saw around an event (old `HITS_EXPLAIN`). | reads | `at`?, `class`?, `group`, `id`?, `points`?, `window_ms`? | 1.0 |
| `audit` | How the edit plays each event of the source take: once, nowhere, twice (old `HITS_AUDIT`). | reads | `group`, `span`? | 1.0 |
| `bars` | Bar by bar: sections, takes, zones, events, written notes (old `DRUMS_BARS`; at most 64 bars). | reads | `from_bar`, `group`, `to_bar`? | 1.0 |
| `slices` | The edit lane's slices, flagged slow or fast (old `SLICES_LIST`). | reads | `flagged`?, `group`, `span`?, `track`? | 1.0 |
| `review` | Every event against the written part (old `DRUMS_REVIEW`). | reads | `fills`?, `group`, `limit`?, `where`? | 1.0 |
| `compare` | One class's events against its written notes (old `DRUMS_COMPARE`). | reads | `class`, `group`, `limit`?, `span`?, `window_ms`? | 1.0 |
| `groove` | Each section's groove (old `DRUMS_GROOVE`). | reads | `group`, `triplets`?, `where`? | 1.0 |
| `notes_in_step` | Whether the MIDI on `track` (where `events_to_notes` wrote the events) plays them where they play (old `DRUMS_HITS_CHECK`, which found its `Drum Hits` track by name; here the call names it, since nothing records where an `events_to_notes` wrote). | reads | `group`, `span`?, `track` | 1.0 |
| `note_map` | The written part's note numbers mapped to classes, learned and by hand (old `DRUMS_REFERENCE_MAP` without `set`). | reads | `group` | 1.0 |
| `fundamental` | A class's fundamental, Hz, read off `sources` after each of `key`'s events, inside `band_hz` (or the class's preset band). | reads | `band_hz`?, `class`, `group`, `key`, `sources` | 1.0 |
| `settings` | The edit settings (old `DRUMS_EDIT_SETTINGS`). | reads | `group` | 1.0 |
| `detect_settings` | The detector settings (old `HITS_SETTINGS` with none given). | reads | `group` | 1.0 |
| `zones` | The zones, protect zones first (old `ZONES_LIST`). | reads | `group` | 1.0 |
| `change_list` | Every event as a change list (old `DRUMS_EDIT_EXPORT`; writing the file is the caller's). | reads | `group` | 1.0 |
| `scope` | What an edit would act on (old `EDIT_SCOPE`). | reads | `scope` | 1.0 |
| `written_notes` | The part as written (the song's drum MIDI): each note of a class, through the group's note map, or of a note number; its time, bar, beat and velocity, a page at a time (old `DRUMS_REFERENCE`). | reads | `group`, `page`?, `span`?, `written` | 1.0 |
| `judge` | How the edit stands: how far every event plays from its line, and the places worth a listen, worst first. | reads | `group`, `kinds`?, `limit`?, `settings`?, `where`? | 1.0 |
| `no_hit` | The markers with no hit under them: where none of its class's mics hears a stroke begin. | reads | `group`, `limit`?, `span`? | 1.0 |
| `moved_clips` | The clips that are no longer where the edit put them: how many, the stretches that went together and how far in ms (early is negative), and each clip. | reads | `group`, `limit`?, `span`? | 1.81 |
| `preview` | What a request would come to, with nothing changed: every event's move, the timing before and after, the places to listen to after. | reads | `items`?, `limit`?, `moves`?, `request` | 1.0 |

## history

| action | does | effect | takes | since |
|---|---|---|---|---|
| `undo` | Take back your own last step, leaving everyone else's alone. | changes |  | 1.0 |
| `redo` | Do again the last step you took back. | changes |  | 1.0 |

## revert

| action | does | effect | takes | since |
|---|---|---|---|---|
| `revert_step` | Take back one step of the shared history (`read.list_steps`) as a new step of your own, which undo takes back. | changes | `keep_later`?, `step` | 1.31 |

## timeline

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_edit_cursor` | Put the edit cursor at `at` seconds. | changes | `at` | 1.0 |
| `set_time_selection` | Select a stretch of time, the edit cursor at its start; none clears it. | changes | `range`? | 1.0 |
| `mark_loop_range` | Mark a stretch to loop, or none. | changes | `range`? | 1.0 |
| `select_tracks` | Select tracks, or add or remove them (`how`). | changes | `how`?, `tracks` | 1.0 |
| `select_envelope_points` | Select points on one lane. | changes | `how`?, `set` | 1.0 |
| `select_items` | Select items, or add or remove them (`how`). | changes | `how`?, `items` | 1.0 |
| `set_razor` | Razor areas: these only (`Only`, the default), added to the others (`Add`: overlapping areas on a track become one), toggled or removed. | changes | `areas`, `how`? | 1.0 |
| `clear_razor` | No razor areas. | changes |  | 1.0 |
| `select_marks` | Select markers and regions. | changes | `how`?, `marks` | 1.0 |
| `clear_selection` | Select nothing: no tracks, items or marks. | changes |  | 1.0 |
| `set_zoom` | Set the zoom, in pixels a second. | changes | `zoom` | 1.0 |
| `zoom_around` | Zoom by `factor`, keeping `at` seconds under the same pixel. | changes | `at`, `factor` | 1.0 |
| `scroll_to` | Put `at` seconds at the window's left edge. | changes | `at` | 1.0 |
| `scroll_tracks` | Scroll the tracks down to `top` pixels. | changes | `top` | 1.0 |
| `set_rows` | Draw the tracks `rows` times the look's track height. | changes | `rows` | 1.0 |
| `set_track_filter` | A case-insensitive name or wildcard pattern. | changes | `pattern` | 1.0 |
| `show_takes_from` | Show only the take lanes with a take of so many stars, 1 to 5. | changes | `stars` | 1.54 |
| `confirm_track_removal` | Open the track deletion preview. | changes | `tracks` | 1.0 |
| `apply_track_view` | Recall a layout here only. | changes | `layout`? | 1.0 |
| `fold_track` | Shut a folder, or open it. | changes | `folded`, `track` | 1.0 |
| `set_track_height` | Draw a track at a height of its own, or the default. | changes | `height`?, `track` | 1.0 |
| `show_lanes` | Show a track's lanes, or only what sounds. | changes | `shown`, `track` | 1.0 |
| `split_kinds` | Give each kind of item on a track (audio, MIDI, lighting, video) a lane of its own in this window, or draw them all on one. | changes | `split`, `track` | 1.0 |
| `cycle_ripple` | Cycle off, per track, all tracks. | changes |  | 1.19 |
| `set_snap` | Snapping on or off. | changes | `on` | 1.0 |
| `set_group_follow` | Keep linked edits together in this window. | changes | `on` | 1.30 |
| `set_grid` | What snapping snaps to. | changes | `grid` | 1.0 |
| `set_rulers` | Change the primary ruler, companion rulers or timecode rate in this window. | changes | `rulers` | 1.0 |
| `show_mark_lane` | Show the markers and regions on a ruler lane in this window, or not. | changes | `lane`, `shown` | 1.37 |
| `set_clock` | How the big clock counts: its main line and the one under it. | changes | `clock` | 1.39 |
| `show_overview` | Show or hide the overview strip over the lanes. | changes | `on` | 1.39 |
| `set_snap_relative` | Items dragged snap relative to where they were (in grid steps) or absolutely (their start on a line). | changes | `on` | 1.0 |
| `set_snap_targets` | Choose the extra points that attract items and edges during a drag. | changes | `targets` | 1.27 |
| `set_follow` | The arrangement following the playhead, or not. | changes | `on` | 1.0 |
| `set_follow_mode` | Follow the playhead continuously or a page at a time. | changes | `continuous` | 1.28 |
| `set_concert_pitch` | Show transposing parts at concert pitch, or as their players read them. | changes | `on` | 1.0 |
| `show_master` | Show or hide the master independently of its lanes. | changes | `on` | 1.0 |
| `show_all_automation` | Show every track's automation (its envelope lanes and its button for them), or hide it all. | changes | `on` | 1.0 |
| `show_last_touched` | The host shows the lane for the control this window last moved. | changes |  | 1.0 |
| `edit_automation_item` | Apply an edit to the automation item in the arrangement. | changes | `edit` | 1.0 |
| `copy_envelope_points` | Copy the selected points into this window's clipboard. | changes |  | 1.0 |
| `paste_envelope_points` | Paste the window's copied points at the edit cursor. | changes |  | 1.0 |

## chart

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_chord` | `chord` from `beat` to where the next chord or rest is written (a chord on beat 1 of a bar of one chord is the bar's). | changes | `bar`, `beat`, `chord` | 1.0 |
| `set_rest` | A rest from `beat` to the next chord: the band stops there. | changes | `bar`, `beat` | 1.0 |
| `carry_over` | The chord written on `beat` taken out: the chord before it in the bar carries on over its beats. | changes | `bar`, `beat` | 1.0 |
| `set_push` | The chord written on `beat` sounds early (`pushed`) `by` an eighth (when it isn't said) or a sixteenth, or late by one, or on its beat. | changes | `bar`, `beat`, `by`?, `pushed` | 1.0 |
| `add_bar` | A new bar after bar `after` in its section, empty (a rest) until a chord is typed on it; `after` 0 is before the first bar. | changes | `after` | 1.0 |
| `insert_bars` | `bars` (as [`ChartAction::WriteBars`] writes them; blank: one empty bar) put in before bar `before`, in its section, the bars from there on moving along. | changes | `bars`, `before` | 1.10 |
| `remove_bar` | Bar `bar` gone, the bars after it closing up. | destroys | `bar` | 1.0 |
| `set_pickup` | The chart opened with a pickup `numerator`/`denominator` long (a quarter: 1, 4): a bar before bar 1 that isn't counted and plays only its own length. | changes | `denominator`, `numerator` | 1.12 |
| `remove_bars` | Bars `from` to `to` gone, both of them too, the bars after them closing up; a section with no bar left goes with them. | destroys | `from`, `to` | 1.10 |
| `name_section` | Section `section` called `name` (`Verse`, `Chorus`, `Tag`: a name a chart has is written as that kind of section, any other as itself). | changes | `name`, `section` | 1.0 |
| `move_section` | Section `section` moved to be section `to`, the others moving up or down. | changes | `section`, `to` | 1.0 |
| `set_key` | The key from bar `bar` on (`A`, `Bb`, `F#m`); blank, the change on that bar taken off (the chart's own key, on bar 1, stays). | changes | `bar`, `key` | 1.0 |
| `transpose_chart` | The chords and written notes `semitones` higher (lower when negative): the whole chart's with its keys, or those of `bars` alone, the key as it is. | changes | `bars`?, `semitones` | 1.11 |
| `transpose_chart_to` | The whole chart in the key on `key` (`A`, `Gb`; major or minor as it is now), its chords and written notes with it; or `bars` alone, the new key written at their start and the old one again after them. | changes | `bars`?, `key`, `way`? | 1.11 |
| `set_lyric` | `words` sung from bar `bar` (blank: none). | changes | `bar`, `words` | 1.0 |
| `set_syllables` | Syllables of verse `verse` (from 1), each written at its own place; the other words of their bars and the other verses stay as they are. | changes | `syllables`, `verse` | 1.9 |
| `set_bar_mark` | A mark on bar `bar` (a dynamic, a tempo or meter change, a repeat sign, an ending, a D.S.), or taken off it (`on` false). | changes | `bar`, `mark`, `on` | 1.0 |
| `write_bars` | `bars` (Keyflow's syntax, bars between `\|`: `C \| Am \| F G`) written over the chart's bars from bar `bar` on, as a paste does; bars past the chart's end are added after it. | changes | `bar`, `bars` | 1.0 |
| `set_chart_text` | The whole chart as `text`, in Keyflow (`.kf`): what the text mode sends when what was typed reads. | changes | `text` | 1.0 |
| `set_cue` | A cue on bar `bar`, in the place of the one like it: words for the band under it (`Tracks only`) or over it (`^Lift`), or an instrument's beside the others' (`@drums Fill`: the instrument, then its words; none: its cue gone). | changes | `bar`, `cue` | 1.0 |
| `set_articulation` | The chord written on `beat` of `bar` accented, short or held, or not (`on` false). | changes | `articulation`, `bar`, `beat`, `on` | 1.0 |
| `add_section` | A new section called `name` (`Chorus`, `Break`, `Chorus (down)`: a note in brackets after it), of `bars` empty bars, after section `after` (0: before the first). | changes | `after`, `bars`, `name` | 1.0 |
| `set_header` | One of the chart's header lines written (blank: taken off). | changes | `field`, `value` | 1.0 |

## mixer_view

| action | does | effect | takes | since |
|---|---|---|---|---|
| `scroll_mixer` | The strips scrolled `by` pixels (left below zero): the wheel. | changes | `by` | 1.0 |
| `scroll_mixer_to` | The strips scrolled so `x` is at the left edge. | changes | `x` | 1.0 |
| `print_path` | Inspect the downstream prints or switch them in one document step. | changes | `operation`?, `track` | 1.0 |
| `mix_versions` | The named mix versions window and its level-matched previews. | changes | `id`?, `operation`? | 1.0 |
| `compare_inserts` | Inspect, store or compare a strip. | changes | `operation`?, `track`? | 1.0 |
| `show_only` | Show the VCA followers or folder/bus inputs. | changes | `track`?, `vca`? | 1.0 |
| `reset_loudness` | The master's loudness (integrated, true peak, its history) measured afresh from now on. | changes |  | 1.0 |

## stage_camera

| action | does | effect | takes | since |
|---|---|---|---|---|
| `recall_camera` | The view on slot `slot`'s preset, a cut (a number key). | changes | `slot` | 1.0 |
| `camera_back` | Back exactly to the preset the view was on, undoing what the hand did (Escape). | changes |  | 1.0 |
| `save_camera` | The view saved as a preset of the venue's on `slot`'s key (Alt or Ctrl with a number), else on the first free one (Ctrl+S). | changes | `slot`? | 1.0 |
| `toggle_follow_cuts` | "Follow cuts" turned over: on, a show's cut moves a view moved by hand; off (the default), it stays until a preset is picked (F). | changes |  | 1.0 |

## chart_view

| action | does | effect | takes | since |
|---|---|---|---|---|
| `note_input_by_name` | Note input by note name (N; MuseScore's): a duration, then a letter. | changes |  | 1.0 |
| `note_input_by_duration` | Note input by duration (M, Shift+N): the pitch, then the duration. | changes |  | 1.0 |
| `note_input_via_syntax` | Keyflow's syntax typed at the cursor (Ctrl+T). | changes |  | 1.0 |
| `note_input_by_degree` | Duration mode (Shift+M): a length chosen, then the key's degrees, 1 to 7, entered as notes or chords; or the lengths alone, as rhythms. | changes | `enters` | 1.0 |
| `enter_degree` | In duration mode a degree of the key, 1 to 7, in the octave closest to the note before, or `octave` octaves from it. | changes | `degree`, `octave`? | 1.0 |
| `choose_length` | The duration by its digit (1 a 64th, 5 a quarter, 7 a whole), in every mode: in duration mode too, where a digit alone is a degree. | changes | `digit` | 1.0 |
| `leave_chart_input` | Out of note input; in Normal mode, nothing selected (Escape). | changes |  | 1.0 |
| `step_chart` | The input's cursor `by` notes on (back below zero); in Normal mode the selection by beat, bar or section (→, ←). | changes | `by` | 1.0 |
| `step_chart_bar` | By bar (Ctrl+→, Ctrl+←). | changes | `by` | 1.0 |
| `extend_chart_selection` | The selection reaching `by` bars further (Shift+→, Shift+←); in note input, as [`ChartViewAction::StepChart`]. | changes | `by` | 1.0 |
| `extend_chart_selection_bar` | The notes selected reaching to the end of the bar, then of the one after (Ctrl+Shift+→), or back to its start (Ctrl+Shift+←); bars selected, by one more; in note input, as [`ChartViewAction::StepChartBar`]. | changes | `by` | 1.2 |
| `extend_chart_to_first` | The selection reaching back to the chart's start (Ctrl+Shift+Home). | changes |  | 1.2 |
| `extend_chart_to_last` | The selection reaching on to the chart's end (Ctrl+Shift+End). | changes |  | 1.2 |
| `select_whole_chart` | Every bar of the chart selected (Ctrl+A). | changes |  | 1.2 |
| `select_whole_chord` | Every note of the chord a note is selected of (Ctrl+Alt+A). | changes |  | 1.6 |
| `select_similar_notes` | Every note of the chart's melodies of the pitch selected; for a rest, every rest as long. | changes |  | 1.6 |
| `select_similar_in_range` | The notes like the one pressed first, in the bars selected. | changes |  | 1.6 |
| `chart_to_first` | The input's cursor to the chart's first or last note (Ctrl+Home, Ctrl+End). | changes |  | 1.0 |
| `chart_to_last` | The input's cursor to the chart's last note (Ctrl+End). | changes |  | 1.0 |
| `step_pitch` | The note a semitone up or down (↑, ↓). | changes | `up` | 1.0 |
| `step_octave` | The note an octave up or down (Ctrl+↑, Ctrl+↓). | changes | `up` | 1.0 |
| `step_diatonic` | The note a step of the key up or down (Alt+Shift+↑, Alt+Shift+↓). | changes | `up` | 1.0 |
| `step_quality` | The chord's quality stepped (Alt+↑, Alt+↓), in any mode. | changes | `up` | 1.0 |
| `respell_note` | The note spelled the other way (J: C♯ for D♭). | changes |  | 1.0 |
| `chart_digit` | A digit (1 to 7): in note input the duration (1 a 64th, 5 a quarter, 7 a whole); in Normal mode the length of the notes selected, a kick on a beat of slashes, or a chord by degree on an empty beat. | changes | `digit` | 1.0 |
| `set_voice` | Notes into voice `voice`, from 1 (Ctrl+Alt+1 to 4); the notes selected moved to it. | changes | `voice` | 1.0 |
| `exchange_voices` | Voices 1 and 2 exchanged in the bars selected. | changes |  | 1.6 |
| `add_interval` | A note `interval` above the chord's top note (Alt+1 to 9, 0 a tenth); below zero, that far under its lowest (Alt+Shift+2 to 9, 0). | changes | `interval` | 1.0 |
| `repeat_note` | The selected note or chord again at the cursor, as long; the notes selected again after themselves (R). | changes |  | 1.0 |
| `chart_copy` | The notes selected kept to paste (Ctrl+C). | changes |  | 1.0 |
| `chart_cut` | The notes selected kept to paste, and made rests (Ctrl+X). | changes |  | 1.0 |
| `chart_paste` | The notes kept written from the note or beat selected (Ctrl+V). | changes |  | 1.0 |
| `chart_paste_half` | The notes copied, pasted at half their length (Ctrl+Shift+Q). | changes |  | 1.3 |
| `chart_paste_double` | The notes copied, pasted at double their length (Ctrl+Shift+W). | changes |  | 1.3 |
| `chart_swap` | What was copied before pasted at the notes selected, and they copied in its place (Ctrl+Shift+X). | changes |  | 1.3 |
| `enter_pitch` | In note input, the key `note` of a MIDI keyboard (60 is middle C) entered at the cursor, spelled by the key signature; with `add`, added to the chord just entered (a key pressed while another is held). | changes | `add`?, `note` | 1.4 |
| `insert_note` | In note input, a note `letter` (A to G) put in before what is at the cursor, the later notes of its voice moved on (Ctrl+Shift+A to G). | changes | `letter` | 1.5 |
| `toggle_slur` | A slur over the notes selected, or away (S). | changes |  | 1.0 |
| `toggle_beam` | One beam over the notes selected in place of the meter's, a note alone by itself, or the meter's again. | changes |  | 1.0 |
| `toggle_tenuto` | The notes selected held their full length, or not. | changes |  | 1.0 |
| `toggle_note_mark` | A note's own `mark` on the notes selected, or away: an X for a head, a ghost note's parentheses, a tremolo (one stroke, two, three, then none), a staccatissimo's wedge, a fall, a drum's flam or drag (one in place of the other), or a cymbal left to ring. | changes | `mark` | 1.6 |
| `add_grace_note` | A grace note a step below each note selected, or away. | changes |  | 1.6 |
| `flip_stem` | The stems of the notes selected turned the other way, or back (X); notes under one beam turn together. | changes |  | 1.8 |
| `toggle_repitch` | Re-pitch on or off (Ctrl+Shift+I): letters give the notes from the cursor new pitches, their rhythm kept. | changes |  | 1.0 |
| `make_tuplet` | `notes` (2 to 9) in the time of the duration chosen, or of each note selected (Ctrl+2 to 9). | changes | `notes` | 1.0 |
| `toggle_dot` | The duration dotted (.). | changes |  | 1.0 |
| `double_duration` | The note twice as long, or half (W, Q). | changes |  | 1.0 |
| `halve_duration` | The note half as long (Q). | changes |  | 1.0 |
| `lengthen_note` | The note a dot longer or shorter (Shift+W, Shift+Q). | changes |  | 1.0 |
| `shorten_note` | The note a dot shorter (Shift+Q). | changes |  | 1.0 |
| `set_accidental` | The next note flat (-1), sharp (1) or natural (0) (-, +, =). | changes | `by` | 1.0 |
| `enter_rest` | A rest (0). | changes |  | 1.0 |
| `enter_space` | A space on chord symbols (`s4`): silent and not drawn, left to a melody written over the bar. | changes |  | 1.0 |
| `toggle_tie` | The note tied to the next (T). | changes |  | 1.0 |
| `chart_delete` | In note input the note before the cursor out; in Normal mode a rest on the beat, or the bar out (Delete). | destroys |  | 1.0 |
| `chart_remove_bar` | The selected bars out (Ctrl+Delete; MuseScore's "remove selected measures"); of notes selected that are part of a bar, them, and the later ones moved up into their place. | destroys |  | 1.0 |
| `chart_letter` | A note `letter` (A to G) in note input; on a beat in Normal mode, a chord symbol begun with it. | changes | `letter` | 1.0 |
| `add_to_chord` | A note `letter` added to the chord (Shift+A to G); on a beat in Normal mode, a chord symbol begun with it. | changes | `letter` | 1.0 |
| `switch_note_target` | Note input onto notes instead of chord symbols, or back (Y). | changes |  | 1.0 |
| `type_chord` | A chord symbol typed on the selected beat (Ctrl+K). | changes |  | 1.0 |
| `type_key_change` | A key change typed from the selected bar (K). | changes |  | 1.0 |
| `type_words` | Words typed for the selected bar (Ctrl+L). | changes |  | 1.0 |
| `type_cue` | A cue typed for the selected bar (Ctrl+E): words for the band, or `@drums Fill` an instrument's. | changes |  | 1.0 |
| `type_frets` | How the selected chord is held typed, a fret for each string, the shape its diagram has there to start from. | changes |  | 1.12 |
| `type_dynamic` | A dynamic typed on the selected beat, or where the notes selected start (Ctrl+D): `mf`. | changes |  | 1.12 |
| `toggle_chord_mark` | In note input, the selected chord accented or short, or not (Shift+V, Shift+S): what's on comes off. | changes | `articulation` | 1.0 |
| `toggle_spelling` | The selected chord, or every chord of the bars selected, written in beat slashes or in its note value, whichever it isn't (/); of notes selected, rhythmic slashes as long, and back. | changes |  | 1.0 |
| `regroup_rhythms` | The bars of the notes selected with their values split, tied, where the meter groups its beats, sounding the same. | changes |  | 1.6 |
| `extend_to_next_note` | Each note selected held through the rests after it, up to the next note of its voice (Alt+W). | changes |  | 1.6 |
| `toggle_push` | The chord on the selected beat pushed an eighth early (') or a sixteenth ("), or late by one, or back on its beat. | changes | `by`? | 1.0 |
| `insert_bar` | A bar added after the selected one (Insert). | changes |  | 1.0 |
| `insert_bar_before` | A bar added before the selected one, in its section (Shift+Insert). | changes |  | 1.10 |
| `rename_section` | The selected section's name typed (Enter). | changes |  | 1.0 |

## midi_item

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_notes` | Add notes to a MIDI item. | changes | `id`, `notes` | 1.0 |
| `remove_notes` | Remove notes, and the expression on them. | destroys | `id`, `notes` | 1.0 |
| `set_note` | Replace one note's fields: place, pitch, velocity, channel, mute, release. | changes | `id`, `note`, `value` | 1.0 |
| `move_notes` | Move notes by `ticks` and `semitones` together; a spelt note is respelt by the interval `semitones` is read as (the `spelling` crate's `Interval::for_semitones`). | changes | `id`, `notes`, `semitones`, `ticks` | 1.0 |
| `copy_notes` | Copy notes `ticks` later and `semitones` higher, as new notes with ids counting up from `first` in the order `notes` names them: the copies keep everything (velocity, channel, spelling moved by the interval, notation). | changes | `first`, `id`, `notes`, `semitones`, `ticks` | 1.0 |
| `resize_note` | Move one note's edges: it starts at `start` and lasts `length` ticks. | changes | `id`, `length`, `note`, `start` | 1.0 |
| `transpose_notes` | Transpose notes by `semitones`; refused if one would leave 0 to 127. | changes | `id`, `notes`, `semitones` | 1.0 |
| `transpose_notes_by_interval` | Transpose notes by an interval named exactly (`steps` letters and `semitones`: a diminished fourth is 3 and 4), spelt notes respelt by it. | changes | `id`, `interval`, `notes` | 1.0 |
| `set_velocity` | Set notes' velocity, 1 to 127. | changes | `id`, `notes`, `velocity` | 1.0 |
| `nudge_velocity` | Add `by` to notes' velocity, kept inside 1 to 127. | changes | `by`, `id`, `notes` | 1.0 |
| `ramp_velocity` | Ramp notes' velocity, in time order, from `from` to `to` (velocity ramp up or down). | changes | `from`, `id`, `notes`, `to` | 1.0 |
| `scale_velocity` | Scale notes' velocity about `pivot` by `factor` (compress below 1, expand above), kept inside 1 to 127. | changes | `factor`, `id`, `notes`, `pivot` | 1.0 |
| `set_notes_muted` | Mute or unmute notes. | changes | `id`, `muted`, `notes` | 1.0 |
| `set_notes_channel` | Put notes on a channel, 0 to 15. | changes | `channel`, `id`, `notes` | 1.0 |
| `remap_channel` | Move every note and channel message on channel `from` to channel `to`. | changes | `from`, `id`, `to` | 1.0 |
| `quantize` | Pull notes' starts (and ends, with `ends`) towards a grid of `grid` ticks from `offset`, by `strength` (0 to 1). | changes | `ends`?, `grid`, `id`, `notes`, `offset`?, `strength` | 1.0 |
| `humanize` | Move notes' starts by up to ±`timing` ticks and their velocity by up to ±`velocity`; one `seed` always gives one result. | changes | `id`, `notes`, `seed`, `timing`, `velocity` | 1.0 |
| `legato` | Lengthen each note to the next note on its pitch and channel, less `gap` ticks. | changes | `gap`, `id`, `notes` | 1.0 |
| `split_note` | Cut a note in two at tick `at`; the second part gets `new_id`. | changes | `at`, `id`, `new_id`, `note` | 1.0 |
| `join_notes` | Join a note with a later one on its pitch and channel: the first lasts to the second's end, the second goes. | changes | `first`, `id`, `second` | 1.0 |
| `add_events` | Add events: channel messages, note expression, sysex, text, key. | changes | `events`, `id` | 1.0 |
| `remove_events` | Remove events. | destroys | `events`, `id` | 1.0 |
| `set_event` | Replace one event. | changes | `event`, `id`, `value` | 1.0 |
| `move_events` | Move events by `ticks`, and their values by `by` (in what they hold: a controller's steps, an expression's units); sysex, text and the like have none. | changes | `by`?, `events`, `id`, `ticks` | 1.0 |
| `draw_expression` | Draw one dimension of a note's own expression: its events from `start` to `end` are replaced by `points`, each held to the next. | changes | `dimension`, `end`, `id`, `note`, `points`, `start` | 1.34 |
| `place_notes` | Put notes on the rows of a layout (a map of named notes, a scale's rows): `notes` each to a pitch of its own and `ticks` later (with `copies`, copies of them, their ids counting up from it), `new` ones added, and the controller events that say which row it is where one pitch is several: `remove_events` gone, then `add_events` put in. | changes | `add_events`?, `copies`?, `id`, `new`?, `notes`?, `remove_events`?, `ticks`? | 1.34 |
| `draw_lane` | Draw a lane freehand: its events on `channel` from `start` to `end` are replaced by `points`. | changes | `channel`, `end`, `id`, `lane`, `points`, `shape`?, `start` | 1.0 |
| `ramp_lane` | Draw a straight line in a lane: its events on `channel` from `start` to `end` are replaced by one every `step` ticks going from `from` to `to`, with ids counting up from `first`. | changes | `channel`, `end`, `first`, `from`, `id`, `lane`, `start`, `step`, `to` | 1.0 |
| `scale_lane` | Scale a lane's values on `channel` from `start` to `end` about `pivot` by `factor`, kept inside its range. | changes | `channel`, `end`, `factor`, `id`, `lane`, `pivot`, `start` | 1.0 |
| `erase_lane` | Erase a lane's events on `channel` from `start` to `end`. | destroys | `channel`, `end`, `id`, `lane`, `start` | 1.0 |
| `set_note_spelling` | Say how a note is written (C# or Db): the spelling must name its pitch. | changes | `id`, `note`, `spelling` | 1.0 |
| `respell_notes` | Write these notes with sharps (`sharps`) or with flats: a black key as C# or Db, a white key as its natural. | changes | `id`, `notes`, `sharps` | 1.0 |
| `clear_note_spelling` | Let the `spelling` rule write these notes again. | changes | `id`, `notes` | 1.0 |
| `set_note_notation` | Replace a note's notation events (articulations, ornaments, dynamics, text, fingering, custom); an empty list clears them. | changes | `id`, `notation`, `note` | 1.0 |
| `add_note_notation` | Add one notation event to a note, after its others. | changes | `id`, `notation`, `note` | 1.0 |
| `clear_note_notation` | Clear these notes' notation events. | destroys | `id`, `notes` | 1.0 |
| `set_content_length` | Set how long the content is, in ticks (0: as long as its last event). | changes | `id`, `length` | 1.0 |
| `join_items` | Join two MIDI items on one track into the first: it lasts to the second's end and takes its notes and events; the second goes. | changes | `first`, `second` | 1.0 |
| `quantize_to` | Quantise to a grid with swing: starts (and ends, or lengths to whole divisions) pulled toward it by `strength` (0 to 1; half twice is three quarters once: iterative quantise is a strength), only those within `within` ticks of a point (0: any) and not those within `leave` (0: none). | changes | `grid`, `id`, `leave`?, `notes`, `strength`, `what`?, `within`? | 1.0 |
| `quantize_to_groove` | Quantise to a groove: starts toward its nearest step by `timing`, velocity and length scaled as the step says by `velocity` and `length` (each 0 to 1). | changes | `groove`, `id`, `length`, `notes`, `timing`, `velocity` | 1.0 |
| `stretch_notes` | Time-stretch notes about tick `anchor` by `factor` (above 0): starts and ends both. | changes | `anchor`, `factor`, `id`, `notes` | 1.0 |
| `set_note_length` | Give notes one length, ticks. | changes | `id`, `length`, `notes` | 1.0 |
| `nudge_note_length` | Add `by` ticks to notes' lengths; shortened, none goes under `least` (a shorter one stays as it is). | changes | `by`, `id`, `least`, `notes` | 1.40 |
| `scale_note_length` | Scale notes' lengths by `factor` (above 0), starts kept. | changes | `factor`, `id`, `notes` | 1.0 |
| `trim_overlaps` | End each note where the next note on its pitch and channel starts, if it overlaps it. | changes | `id`, `notes` | 1.0 |
| `fix_lengths_to_grid` | Round notes' lengths to whole `grid`s (at least one). | changes | `grid`, `id`, `notes` | 1.0 |
| `strum_chords` | Strum the chords among the notes (notes starting on one tick): each chord's starts spread by the shape, ends kept; `seed` for its jitter. | changes | `id`, `notes`, `seed`, `shape` | 1.0 |
| `invert_notes` | Mirror the notes' pitches about an axis (a pitch, or a scale's degrees). | changes | `axis`, `id`, `notes` | 1.0 |
| `reverse_pitches` | Play the pitches back to front, rhythm kept. | changes | `id`, `notes` | 1.0 |
| `retrograde_notes` | Play the notes back to front in time, within the span they fill, pitches kept. | changes | `id`, `notes` | 1.0 |
| `transpose_in_key` | Transpose by `steps` of a scale: a note off it keeps its distance above the degree below it. | changes | `id`, `notes`, `scale`, `steps` | 1.0 |
| `snap_to_scale` | Move each note off the scale onto it, `toward` up, down or the nearer. | changes | `id`, `notes`, `scale`, `toward` | 1.0 |
| `add_chord_tones` | Stack a chord on each note, in the scale: a note `degrees` above it for each (2 and 4 a triad), with ids counting up from `first`. | changes | `degrees`, `first`, `id`, `notes`, `scale` | 1.0 |
| `invert_chords` | Invert each chord among the notes: its lowest note an octave up (`up`), or its highest an octave down. | changes | `id`, `notes`, `up` | 1.0 |
| `spread_voicing` | Drop a voicing: in each chord of `drop` notes or more, the `drop`th highest goes an octave down (drop 2, drop 3). | changes | `drop`, `id`, `notes` | 1.0 |
| `limit_velocity` | Keep notes' velocity inside `low` to `high`. | changes | `high`, `id`, `low`, `notes` | 1.0 |
| `curve_velocity` | Ramp notes' velocity in time order from `from` to `to` along a curve. | changes | `from`, `id`, `notes`, `shape`, `to` | 1.0 |
| `accent_grid` | Add `amount` to the velocity of notes starting on every `every`th point of the grid (the first, the fifth, …), kept inside 1 to 127. | changes | `amount`, `every`, `grid`, `id`, `notes` | 1.0 |
| `split_notes_at` | Cut notes at each tick of `at` inside them; new parts get ids counting up from `first`, and no notation (the attack keeps it). | changes | `at`, `first`, `id`, `notes` | 1.0 |
| `split_notes_at_grid` | Cut notes at every grid point inside them. | changes | `first`, `grid`, `id`, `notes` | 1.0 |
| `glue_notes` | Join notes on one pitch and channel that follow each other with at most `max_gap` ticks between (overlapping ones too) into the first. | changes | `id`, `max_gap`, `notes` | 1.0 |
| `remove_duplicate_notes` | Remove notes on the pitch and channel of an earlier one starting within `tolerance` ticks of it (de-flam, doubled notes). | destroys | `id`, `notes`, `tolerance` | 1.0 |
| `restore_played` | Put notes that were moved to the grid as they were recorded back where they were played ([`MidiItem::played`]); those of `notes` that weren't are left as they are. | changes | `id`, `notes` | 1.63 |
| `forget_played` | Let go of when notes were played: where they are now is where they stay ([`MidiItemAction::RestorePlayed`] has nothing to go back to). | changes | `id`, `notes` | 1.63 |
| `set_notes_voice` | Put notes in one of a staff's voices, 1 to 4: how they're written, never how they sound. | changes | `id`, `notes`, `voice` | 1.63 |
| `set_notes_staff` | Put notes on a grand staff's upper (1) or lower (2) staff; none: by their pitch. | changes | `id`, `notes`, `staff`? | 1.63 |
| `set_notes_written` | Write notes at a length and place other than what's played, ticks: `length` long (none: as played), `later` than they're played (less than 0: before). | changes | `id`, `later`?, `length`?, `notes` | 1.63 |
| `mark_notes` | Put an articulation or a dynamic on notes, or take it off; with no `on`, off when all of them have it. | changes | `id`, `mark`, `notes`, `on`? | 1.63 |
| `transform` | The logical editor's "do" (#836): `steps` run in order on the notes `target` names (resolved once, before the first; a note a step removed is left out of the steps after), as one edit and one undo step. | changes | `id`, `steps`, `target` | 1.0 |
| `edit_items` | One edit made over several MIDI items as if they were one, and one undo step: `edit` sees `first`'s content and the notes sounding in `others`, each at the tick of `first` where it plays (all of them as many whole notes later as it takes for none to be before 0; see [`crate::together`] for the ids the others' notes go by). | changes | `edit`, `extend`?, `first`, `others`? | 1.34 |
| `move_notes_to_item` | Notes moved to another MIDI item, playing when they did: `first` is the id the first has there, the rest counting up from it. | changes | `copy`?, `first`, `id`, `notes`, `to` | 1.34 |

## video_item

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_video_source` | Play other media in a video item; `info` is what it is, if known. | changes | `id`, `info`?, `source` | 1.0 |
| `move_video` | Move a video item, and its sound by the same amount, in seconds. | changes | `id`, `position`, `track` | 1.0 |
| `trim_video` | Move a video item's edges to `start` and `end` seconds; its sound's edges move as far. | changes | `end`, `id`, `start` | 1.0 |
| `slip_video` | Slide a video item's picture (and sound) under its edges by `by` seconds; positive shows later picture. | changes | `by`, `id` | 1.0 |
| `split_video` | Cut a video item in two at `at` seconds, where one of its frames starts; its sound is cut there too, the second part of it getting `new_audio_id`. | changes | `at`, `id`, `new_audio_id`?, `new_id` | 1.0 |
| `set_video_rate` | Set how fast a video item (and its sound) plays: 1 as recorded. | changes | `id`, `rate` | 1.0 |
| `set_video_fades` | Set a video item's fades, in seconds, and whether they fade to black or to transparent. | changes | `fade_in`, `fade_out`, `id`, `to` | 1.0 |
| `set_opacity` | Set how opaque a video item is: 1 opaque, 0 not seen. | changes | `id`, `opacity` | 1.0 |
| `set_crop` | Cut shares of the picture off each side: 0 none, each pair less than 1 together. | changes | `crop`, `id` | 1.0 |
| `set_fit` | Fit the picture in the frame, fill the frame with it, or stretch it to the frame. | changes | `fit`, `id` | 1.0 |
| `set_orientation` | Flip the picture, and turn it by 0 to 3 quarter turns clockwise. | changes | `id`, `orientation` | 1.0 |
| `link_audio` | Make an audio item a video item's sound: they move together from now on. | changes | `audio`, `id` | 1.0 |
| `unlink_audio` | Let a video item and its sound move apart. | changes | `id` | 1.0 |

## video_capture

| action | does | effect | takes | since |
|---|---|---|---|---|
| `arm_video_capture` | Get ready to record from a source in one of its formats. | changes | `format`, `source` | 1.0 |
| `disarm_video_capture` | Stop being ready. | changes |  | 1.0 |
| `start_video_capture` | Start writing `file`, for an item on `track` from `started` seconds on the ruler, which is `started_audio` on the audio clock. | changes | `alignment`, `file`, `started`, `started_audio`, `track` | 1.0 |
| `realign_video_capture` | A newer measurement of the clocks. | changes | `alignment` | 1.0 |
| `stop_video_capture` | Stop writing; ready again. | changes |  | 1.0 |

## timebase

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_project_timebase` | Set the project's default timebase for items. | changes | `timebase` | 1.0 |
| `set_track_timebase` | Set a track's timebase for its items, or `null` to use the project's. | changes | `timebase`?, `track` | 1.0 |

## audio_item

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_source` | Play other media in an audio item. | changes | `id`, `source` | 1.0 |
| `set_item_gain` | Set an audio item's own gain: 1 unchanged, 0 silent, at most 4. | changes | `gain`, `id` | 1.0 |
| `set_channel_mode` | Choose which channels an audio item plays: normal, mono, left or right. | changes | `channels`, `id` | 1.0 |
| `set_item_polarity` | Flip both sides without changing the gain control. | changes | `id`, `inverted` | 1.0 |
| `set_stretch_mode` | Choose what stretching an audio item looks after: balanced, attacks or sustained. | changes | `id`, `mode` | 1.0 |
| `relink` | Find media again: every audio item playing `from` (missing, moved, renamed) plays `to` instead. | changes | `from`, `to` | 1.0 |

## tuning

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_tuned_notes` | Write down the notes heard in a take (what analysing it answers), in place of any it had. | changes | `id`, `notes` | 1.1 |
| `move_tuned_notes` | Move notes' pitch by so many semitones from where they are now (0.25 is 25 cents up). | changes | `id`, `notes`?, `semitones` | 1.1 |
| `set_tuned_pitch` | Put one note at a pitch: a MIDI note number with a fraction, 57.5 being A3 and 50 cents. | changes | `id`, `note`, `pitch` | 1.1 |
| `snap_tuned_notes` | Snap notes to a scale, by a strength. | changes | `doubtful`?, `id`, `notes`?, `snap`? | 1.1 |
| `set_tuned_drift` | Keep so much of notes' slow drift: 1 as sung, 0 none. | changes | `amount`, `id`, `notes`? | 1.1 |
| `set_tuned_vibrato` | Keep so much of notes' vibrato: 1 as sung, 0 none, up to 2. | changes | `amount`, `id`, `notes`? | 1.1 |
| `set_tuned_formant` | Move notes' formants (the size of the voice), in semitones. | changes | `id`, `notes`?, `semitones` | 1.1 |
| `set_tuned_transition` | Smooth corrections into the next voiced note, in milliseconds per side. | changes | `id`, `milliseconds`, `notes`? | 1.17 |
| `set_tuned_gain` | Set notes' level, in decibels. | changes | `gain`, `id`, `notes`? | 1.1 |
| `set_tuned_time` | Make a note start and end elsewhere, in seconds of the recording. | changes | `end`, `id`, `note`, `start` | 1.1 |
| `split_tuned_note` | Cut a note in two at a second of the recording. | changes | `at`, `id`, `note`, `sung`? | 1.1 |
| `join_tuned_notes` | Join notes that follow one another into one, which keeps what was asked of the first. | changes | `id`, `notes` | 1.1 |
| `reset_tuned_notes` | Play notes as sung again. | changes | `id`, `notes`? | 1.1 |
| `bypass_tuning` | Play the take as recorded and keep its edits (before), or play them again (after). | changes | `bypass`, `id` | 1.1 |
| `clear_tuning` | Forget the take's notes and everything asked of them. | destroys | `id` | 1.1 |

## tuner

| action | does | effect | takes | since |
|---|---|---|---|---|
| `analyse_takes` | Hear audio items' takes (one voice at a time) and write down their notes: pitch, start, end, and how sure it is. | changes | `again`?, `items` | 1.1 |
| `render_tuned_take` | Write a take as it's tuned to a WAV file (32-bit float, at the recording's own rate and length): a full path to a file that isn't there yet. | changes | `file`, `id` | 1.1 |

## tuning_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_tuned_notes` | A take's notes: where each is, its pitch, how many cents it's off the nearest note, how sure that is, what's asked of it; and the scale they fit best. | reads | `id` | 1.1 |
| `propose_tuning` | What a snap to a scale would do, note by note, and the notes a person should look at first. | reads | `id`, `snap`? | 1.1 |
| `measure_tuning` | Render the take as it's tuned, hear it again, and say how far each note landed from where it was asked to be, and how much the colour of the voice changed. | reads | `id` | 1.1 |
| `get_sung_curve` | The pitch and loudness sung, every 5 ms: what an editor draws. | reads | `id` | 1.1 |

## midi_selection

| action | does | effect | takes | since |
|---|---|---|---|---|
| `select_notes` | These notes. | changes | `how`?, `item`, `notes` | 1.0 |
| `select_where` | Every note a filter holds for (REAPER's event filter, the logical editor's "find"). | changes | `filter`, `how`?, `item` | 1.0 |
| `select_similar` | Every note like `to` in every way `by` names; `bar` is the bar's length in ticks, for a beat position. | changes | `bar`?, `by`, `how`?, `item`, `to` | 1.0 |
| `invert_selection` | Every note that wasn't selected, and none that was. | changes | `item` | 1.0 |
| `select_beside` | These notes of another item too, instead of what was selected in it; what's selected elsewhere stays. | changes | `item`, `notes`? | 1.34 |
| `select_events` | Controller points. | changes | `events`, `how`?, `item` | 1.0 |
| `select_events_where` | Controller points a filter holds for. | changes | `filter`, `how`?, `item` | 1.0 |
| `select_none` | Nothing. | changes |  | 1.0 |

## session

| action | does | effect | takes | since |
|---|---|---|---|---|
| `join` | Arrive on a device, with a name and a role (the role the carrier's door admitted them as: the room's pass for a member, the guests' pass for a guest). | changes | `at_ms`, `device`, `kind`?, `name`, `role` | 1.0 |
| `leave` | Leave from this device. | changes |  | 1.0 |
| `set_presence` | Say what you're doing now. | changes | `at_ms`, `presence` | 1.0 |
| `claim` | Say that something is yours for now. | changes | `at_ms`, `strength`, `what` | 1.66 |
| `release_claim` | Say that something is no longer yours. | changes | `what` | 1.66 |
| `break_claim` | End what someone else holds: the leader does (any member, without one), and a person their own agent's. | changes | `person`, `what` | 1.66 |
| `follow` | Follow someone (their view and playhead), or no one. | changes | `whom`? | 1.0 |
| `gather` | Bring everyone here: they all follow whoever says so, until they look elsewhere themselves. | changes |  | 1.53 |
| `set_role` | Give someone a role. | changes | `person`, `role` | 1.0 |
| `seat` | Take a seat of the band or the crew, or give someone theirs (whoever may choose what everyone has open: the leader, when there is one); none: they get up. | changes | `person`, `seat`? | 1.60 |
| `rename` | Change your name. | changes | `name` | 1.0 |
| `set_together` | Play one transport together, or each on your own. | changes | `together` | 1.0 |

## sync

| action | does | effect | takes | since |
|---|---|---|---|---|
| `lock` | Stop syncing: others' edits wait, this device's stay here. | changes |  | 1.0 |
| `unlock` | Sync again: this device's edits go out, the others' come in. | changes |  | 1.0 |

## connection

| action | does | effect | takes | since |
|---|---|---|---|---|
| `share` | Share this session: anyone with its invite may join (old `SESSION_TOGETHER_SHARE`). | changes |  | 1.0 |
| `connect` | Connect to someone's session by its invite (old `SESSION_TOGETHER_JOIN`, `ROOM_JOIN`'s link). | changes | `invite` | 1.0 |
| `disconnect` | Leave the shared session, or stop sharing it. | changes |  | 1.0 |

## transport_link

| action | does | effect | takes | since |
|---|---|---|---|---|
| `follow_clock` | Follow an outside clock. | changes | `source` | 1.0 |
| `lead_clock` | Lead others through these. | changes | `outputs` | 1.0 |
| `free_clock` | Keep Studio's own time, following and leading nothing. | changes |  | 1.0 |
| `set_clock_offset` | The song's time minus the outside clock's, in seconds. | changes | `seconds` | 1.0 |
| `set_follow_offset` | How late the outside player's sound is after the place it sends, ms (its output latency): what's heard from Studio is lined up with what's heard from it. | changes | `ms` | 1.0 |
| `set_frame_rate` | The rate timecode is read and written at. | changes | `rate` | 1.0 |
| `set_arrangement` | The outside player's arrangement (read from its file), or none. | changes | `arrangement`? | 1.0 |
| `control_remote` | Control the outside player followed over OSC as well (Studio its remote: play, stop and seek go there), or no longer (`None`). | changes | `password`?, `remote`? | 1.0 |
| `set_link_role` | Who moves the transport (the mode selector): Studio's own engine (what's followed let go of, kept), following, or following and controlling the remote kept. | changes | `password`?, `role` | 1.0 |
| `set_link_mode` | One move between following, remote and detached (the mode selector). | changes | `host`?, `mode`, `password`?, `port`?, `remote_port`? | 1.0 |
| `detach` | Let go of the outside player for now: Studio's own transport again, the link kept. | changes |  | 1.0 |
| `attach` | Follow (and control) it again: Studio goes where it is. | changes |  | 1.0 |
| `connect_ableton` | Studio Ableton Live's remote, by Live's address: Live's Studio Link is told where Studio is (`/studio/hello`, to `port`), Studio follows it over OSC on `listen` and controls it, and the answer comes once Live's transport is heard (role remote, locked), within `seconds` ([`Connected`]). | changes | `host`, `listen`?, `password`?, `port`?, `seconds`? | 1.0 |
| `find_ableton` | The Lives on this network with Studio Link: asked by a broadcast to `port` (none, each of [`COMMAND_PORTS`]), those that answer within `seconds` ([`FoundLive`]). | reads | `port`?, `seconds`? | 1.0 |

## key_bindings

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_reaper_keys` | Select the REAPER layout plus imported overrides, or return to Studio. | changes | `bindings`? | 1.20 |
| `add_profile` | A new, empty profile. | changes | `name` | 1.0 |
| `remove_profile` | Take a profile of bindings away. | changes | `name` | 1.0 |
| `use_profile` | Use a profile's bindings, or none. | changes | `name`? | 1.0 |
| `bind_keys` | Bind keys in a profile. | changes | `binding`, `profile` | 1.0 |
| `unbind_keys` | Take a binding out of a profile. | changes | `context`?, `keys`, `profile` | 1.0 |
| `bind` | Keys bound to an action as your own change, over the keymap's files: the same keys there are replaced. | changes | `binding` | 1.0 |
| `unbind` | Keys taken away, as your own change over the keymap's files. | changes | `context`?, `keys` | 1.0 |
| `reset` | Your change to keys undone: the keymap's files' binding again. | changes | `context`?, `keys` | 1.0 |
| `reset_all` | Every change of yours undone. | changes |  | 1.0 |
| `list` | The keymap as it stands: every binding, or those in a context or running an action (a read, answered by the window). | reads | `context`? | 1.0 |
| `for_action` | The keys that run an action (a read, answered by the window). | reads | `name` | 1.0 |
| `conflicts` | What `keys` in `context` would replace or clash with: the binding on them, or one they start or that starts them (a read, answered by the window). | reads | `context`?, `keys` | 1.0 |
| `bind_mouse` | A mouse binding as your change, over the factory's mouse map. | changes | `binding` | 1.0 |
| `unbind_mouse` | A mouse binding taken away, as your change. | changes | `held`?, `place` | 1.0 |
| `reset_mouse` | Your change to a mouse binding undone: the factory's again. | changes | `held`?, `place` | 1.0 |
| `list_mouse` | The mouse map as it stands: every place, keys and behaviour, and the behaviours each place offers (a read, answered by the window). | reads |  | 1.0 |

## macros

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_macros` | Every macro here, the shipped ones among them. | reads |  | 1.32 |
| `save_macro` | Keep a macro on this device; one of yours with its name is replaced. | changes | `macro` | 1.32 |
| `delete_macro` | Delete one of yours, or one in the song's folder or this device's. | destroys | `name` | 1.32 |
| `run_macro` | Run one on what's selected in the window, as one undo step. | changes | `name`, `with`? | 1.32 |
| `record_macro` | Start noting what's done in the window as steps, or stop and answer them. | changes | `on` | 1.32 |
| `export_macro` | Write a macro as a file others can have: into the song's folder (`song`), this device's folder of macros (`folder`), or any other folder by its path. | changes | `name`, `to` | 1.65 |
| `import_macro` | Put the macro in a file among this device's. | changes | `file` | 1.65 |
| `review_macro` | You've read the steps of a macro that came in a file: it may run here, until the file changes. | changes | `macro` | 1.65 |

## control_surface

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_surface` | A surface, with its controls and any mappings. | changes | `surface` | 1.0 |
| `remove_surface` | Take a surface away, with its mappings. | changes | `id` | 1.0 |
| `map_control` | Map a control. | changes | `mapping`, `surface` | 1.0 |
| `set_guard` | How each button that runs exactly `call` is pressed for it. | changes | `call`, `guard` | 1.61 |
| `unmap_control` | Take a control's mapping out of a zone. | changes | `control`, `modifiers`?, `surface`, `zone`? | 1.0 |
| `bank_surface` | Move the bank by this many strips (mackie's bank and channel buttons). | changes | `by`, `surface` | 1.0 |
| `go_to_zone` | Show another zone's mappings. | changes | `surface`, `zone` | 1.0 |
| `set_flip` | Swap what each strip's fader and knob do, or put them back. | changes | `on`, `surface` | 1.0 |
| `learn_control` | Map `target` to the next control moved: on `surface`, or on any. | changes | `guard`?, `surface`?, `target` | 1.0 |
| `cancel_learn` | Wait for no control any more. | changes |  | 1.0 |
| `hear_control` | The control waited for was moved: it does what was being learned. | changes | `control`, `surface` | 1.0 |

## midi_device

| action | does | effect | takes | since |
|---|---|---|---|---|
| `enable_input` | Use an input, or not. | changes | `enabled`, `port` | 1.0 |
| `set_input_channels` | The channels an input lets through. | changes | `channels`, `port` | 1.0 |
| `map_input_channel` | Move everything an input lets through to one channel (1 to 16), or not. | changes | `port`, `to`? | 1.0 |
| `set_input_sync` | Follow an input's clock and transport, or not. | changes | `clock`, `port`, `transport` | 1.0 |
| `enable_output` | Use an output, or not. | changes | `enabled`, `port` | 1.0 |
| `set_output_sync` | Send an output clock and transport, or not. | changes | `clock`, `port`, `transport` | 1.0 |
| `set_patch_lead` | Send an output a set's next song's patches `ms` before the song (at most [`MOST_PATCH_LEAD_MS`]). | changes | `ms`, `port` | 1.57 |
| `virtual_note` | Play a note into the virtual keyboard ([`VIRTUAL_KEYBOARD`]): on with its velocity (1 to 127), or off; `channel` 1 to 16. | changes | `channel`?, `note`, `on`, `velocity`? | 1.0 |
| `virtual_control` | Move a controller of the virtual keyboard's, as [`VirtualNote`](Self::VirtualNote) plays a note of it: `controller` and `value` 0 to 127 (64 the sustain pedal, 1 the modulation wheel). | changes | `channel`?, `controller`, `value` | 1.71 |
| `virtual_bend` | Bend the virtual keyboard's notes: -8192 to 8191, 0 the middle. | changes | `channel`?, `value` | 1.71 |

## midi_audition

| action | does | effect | takes | since |
|---|---|---|---|---|
| `hear_notes` | Sound these notes on the instrument of the item's track, and end the ones heard before that aren't among them. | changes | `item`, `ms`?, `notes` | 1.42 |
| `solo_items` | Hear these items alone, as if every other that sounds were muted. | changes | `items` | 1.42 |

## plugin_host

| action | does | effect | takes | since |
|---|---|---|---|---|
| `activate` | Make it ready to process at `rate`, in blocks of at most `max_frames`. | changes | `instance`, `max_frames`, `rate` | 1.0 |
| `deactivate` | Let go of what processing needs: it isn't ready until it's activated again. | changes | `instance` | 1.0 |
| `start_processing` | Start an active instance's sound. | changes | `instance` | 1.0 |
| `stop_processing` | Stop an instance's sound; it stays active. | changes | `instance` | 1.0 |

## set_playback

| action | does | effect | takes | since |
|---|---|---|---|---|
| `play_song` | Play `song` from `from` seconds, now. | changes | `from`?, `song` | 1.0 |
| `stop_song` | Stop. | changes |  | 1.0 |
| `queue_song` | Play `song` from its start when the playing song reaches `at` seconds (its end), on that very frame. | changes | `at`, `song` | 1.0 |
| `unqueue` | Call off what's queued. | changes |  | 1.0 |
| `prepare_song` | Hold `song` ready, wherever the set stands: before those only next in line. | changes | `song` | 1.44 |
| `release_song` | Let go of `song`, made ready: it's loaded again when it's gone to. | changes | `song` | 1.44 |
| `set_memory_budget` | The most memory the songs held ready may take, bytes; none is half of this machine's. | changes | `bytes`? | 1.44 |

## show_log

| action | does | effect | takes | since |
|---|---|---|---|---|
| `start_log` | Write what happens from now on in a new file of `folder` (none: the show logs' own, beside the setlists). | changes | `folder`? | 1.56 |
| `stop_log` | End the log: its file is whole and on the disk. | changes |  | 1.56 |

## show_mode

| action | does | effect | takes | since |
|---|---|---|---|---|
| `enter_show` | Check the set, and lock it: refused while anything found would stop the show, naming it. | changes |  | 1.56 |
| `leave_show` | Edits and background work again. | changes |  | 1.56 |
| `start_listening` | Somebody listens now, here or on a phone: renders, bounces, listens and measurements wait in `jobs.list_jobs` until that ends, and whatever an agent asks that changes the song or what plays is refused with the reason, faders, play and stop too. | changes |  | 1.85 |
| `stop_listening` | What waited goes on, and agents may edit again. | changes |  | 1.85 |
| `check_show` | The check alone: read it with `read.get_show_mode`. | changes |  | 1.56 |

## show_recording

| action | does | effect | takes | since |
|---|---|---|---|---|
| `start_show_recording` | Record from now on, in a new folder in `folder`, or in `Show Recordings` beside the setlists. | changes | `folder`? | 1.56 |
| `stop_show_recording` | End it: every file whole. | changes |  | 1.56 |
| `set_inputs` | Record these inputs of the sound card (from 0), or with none said every one it has. | changes | `inputs`? | 1.56 |
| `set_prints` | Record these of what is played, too. | changes | `prints` | 1.56 |
| `set_with_show` | Whether show mode begins and ends one. | changes | `on` | 1.56 |
| `drop_marker` | Mark what is heard now: in the show's log, and in the song open unless the show has it locked. | changes | `color`?, `name`? | 1.56 |

## standby

| action | does | effect | takes | since |
|---|---|---|---|---|
| `stand_by` | Stand by for the computer at `main` (`host` or `host:port`), or for the one before with none said. | changes | `main`? | 1.62 |
| `stand_alone` | Stand by for nobody: whatever plays, plays on. | changes |  | 1.62 |
| `take_over` | Take the show over now. | changes |  | 1.62 |
| `give_back` | Give the show back to Main, and stand by for it again. | changes |  | 1.62 |
| `set_policy` | When it takes over: by itself once Main has been quiet for `quiet_ms`, or only on a press; and the input Main's tone is heard on, from 0. | changes | `automatic`, `quiet_ms`, `tone`? | 1.62 |

## call

| action | does | effect | takes | since |
|---|---|---|---|---|
| `say` | Show a call on every screen of the session, in place of the one standing. | changes | `kind`, `lands_at`?, `text`? | 1.58 |
| `clear` | Take the call standing off every screen. | changes |  | 1.58 |
| `set_spoken` | Speak calls into the guide a bar before they happen, or not: heard where the song's guide is, by the players alone. | changes | `on` | 1.58 |

## player_click

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_players_click` | How finely the click goes on these outputs, which only a player hears. | changes | `every`, `outputs` | 1.60 |

## setlist_lighting

| action | does | effect | takes | since |
|---|---|---|---|---|
| `copy_to_set` | The open song's fixture types and patch, safety rules, palettes and desk into every other song of `setlist` whose session folder is here: written into each song's session text as the difference from what it holds, so the song takes it as one undo step when it next opens. | changes | `setlist` | 1.0 |

## setlist

| action | does | effect | takes | since |
|---|---|---|---|---|
| `create_setlist` | A new, empty setlist (old `STUDIO_SET_CREATE`). | changes | `details`?, `id`, `name` | 1.0 |
| `rename_setlist` | Rename a setlist. | changes | `name`, `setlist` | 1.0 |
| `set_details` | Every one of its details (old `STUDIO_SET_UPDATE`). | changes | `details`, `setlist` | 1.0 |
| `change_details` | Those of its details that differ from `from` (as they were when it was changed) to `to`; the others stay as they are now, so what was changed elsewhere since is kept. | changes | `from`, `setlist`, `to` | 1.0 |
| `delete_setlist` | Old `STUDIO_SET_DELETE`: its file goes, and its place in its event. | destroys | `setlist` | 1.0 |
| `duplicate_setlist` | A copy, under a new id and name, started from it (in no event's show order: place it). | changes | `id`, `name`, `setlist` | 1.0 |
| `add_entry` | Add `piece` at `at` (from 0; the end when not given). | changes | `at`?, `piece`, `setlist` | 1.0 |
| `add_reference_song` | Add a song by its title and where to hear it (`reference`, a link), whether or not the library has it: the library's when it has one of that title, else an entry shown by its title, which is the song once one of that title is made. | changes | `artist`?, `at`?, `reference`?, `setlist`, `title` | 1.0 |
| `remove_entry` | Old `STUDIO_SET_SONG_REMOVE`. | destroys | `entry`, `setlist` | 1.0 |
| `move_entry` | Move an entry to place `to` (from 0) (old `STUDIO_SET_SONG_MOVE`, `SESSION_SONG_SET`'s `to`). | changes | `entry`, `setlist`, `to` | 1.0 |
| `set_entry_key` | Play a song entry in `key`; none goes back to the song's own (old `STUDIO_SET_SONG_KEY`). | changes | `entry`, `key`?, `setlist` | 1.0 |
| `set_entry_arrangement` | Play an arrangement of a song entry's song; none: as recorded. | changes | `arrangement`?, `entry`, `setlist` | 1.0 |
| `set_entry_tempo` | Play a song entry at `tempo` (BPM); none goes back to the song's own. | changes | `entry`, `setlist`, `tempo`? | 1.0 |
| `set_entry_hears` | What's heard with the band on a song: the click, the guide, which tracks. | changes | `entry`, `hears`, `setlist` | 1.0 |
| `set_entry_rig` | The rig `seat` plays a song on; none: what the song has. | changes | `entry`, `preset`?, `seat`, `setlist` | 1.0 |
| `set_entry_show` | A song's lights: its own show, a generated one, by hand, none. | changes | `entry`, `setlist`, `show` | 1.0 |
| `set_entry_words` | What's projected on a song. | changes | `entry`, `setlist`, `words` | 1.0 |
| `set_entry_capo` | The guitars' capo on a song, by fret; 0: none. | changes | `capo`, `entry`, `setlist` | 1.0 |
| `set_entry_count_in` | Bars counted before a song (0: none); not given: the song's own. | changes | `bars`?, `entry`, `setlist` | 1.0 |
| `set_entry_stems` | The stems muted or trimmed on a song, all of them: a layer over its own mix, which stays as it is. | changes | `entry`, `setlist`, `stems`? | 1.47 |
| `set_entry_patches` | Which patches hardware is put on for this date, in place of the song's own: the whole list (empty: as the song has them). | changes | `entry`, `patches`?, `setlist` | 1.57 |
| `set_entry_timecode` | What timecode sent from here says where the song starts on this date (`01:00:00:00`); none: the song's own time. | changes | `entry`, `setlist`, `timecode`? | 1.61 |
| `set_entry_pad` | The pad played under a song's end: a sound file, or a folder of them named by their keys; none: no pad. | changes | `entry`, `pad`?, `setlist` | 1.47 |
| `set_entry_master` | Album bounds in seconds, fades and following gap in ms, optional limiter settings in tenths of a dB and the recording code. | changes | `album`, `entry`, `part`?, `setlist` | 1.16 |
| `set_entry_notes` | Write an entry's notes, in place of what they were. | changes | `entry`, `notes`, `setlist` | 1.0 |
| `set_entry_colour` | Old `SESSION_SONG_SET`'s `color`. | changes | `colour`?, `entry`, `setlist` | 1.0 |
| `set_entry_transition` | How the set goes on from an entry to the next. | changes | `entry`, `setlist`, `transition` | 1.0 |
| `set_lineup` | Who's on a setlist: its whole lineup (seats, holders and hand-overs, song-only parts, monitors). | changes | `lineup`, `setlist` | 1.0 |
| `put_event` | Make event `event.id`, or change every field of it (old `STUDIO_SERIES_PUT` for a recurring one). | changes | `event` | 1.0 |
| `create_occurrence` | Recurring event `event`'s occurrence on `date`: an event with id `<event>_<date>`, its name, times, venue, notes, monitors and crew from the recurring one, and an empty show order. | changes | `date`, `event` | 1.0 |
| `remove_event` | The event goes; its setlists stay, in no event. | destroys | `event` | 1.0 |
| `add_slot` | Add `slot` to the show order at `at` (the end when not given). | changes | `at`?, `event`, `slot` | 1.0 |
| `remove_slot` | Slot number `slot` (from 0) goes; its setlists stay, in no event. | destroys | `event`, `slot` | 1.0 |
| `place_setlist` | Put `setlist` in slot `slot` at `at` (the end of it when not given), out of wherever it was. | changes | `at`?, `event`, `setlist`, `slot` | 1.0 |
| `unplace_setlist` | Take `setlist` out of its event. | changes | `setlist` | 1.0 |
| `set_crew` | The event's crew: a lineup with no songs. | changes | `crew`, `event` | 1.0 |
| `put_person` | Make person `person.key`, or change every field of them. | changes | `person` | 1.0 |
| `remove_person` | Refused while they're in a lineup or a team. | destroys | `person` | 1.0 |
| `put_team` | Make team `team.id`, or change every field of it. | changes | `team` | 1.0 |
| `remove_team` | Take a team away; its people stay. | destroys | `team` | 1.0 |
| `publish_setlist` | Send the setlist as it is now: its next revision, kept as sent. | changes | `by`?, `date`?, `note`?, `setlist` | 1.0 |

## library

| action | does | effect | takes | since |
|---|---|---|---|---|
| `put_song` | Put `song` in the library, or change every field of the one with its id (old `STUDIO_LIBRARY_SONG_PUT`). | changes | `folder`?, `song` | 1.0 |
| `remove_song` | Take song `id` out of the library. | destroys | `id` | 1.0 |
| `set_artist` | Who song `id` is by, as its rows say it ("Nights Out · 2:03"); none, or only spaces, for nobody named. | changes | `artist`?, `id` | 1.0 |
| `set_song_tags` | Song `id`'s tags, all of them (each kept lowercase, once). | changes | `id`, `tags`? | 1.0 |
| `set_song_stage` | How far along song `id` is as studio work; none for not studio work. | changes | `id`, `stage`? | 1.0 |

## perform

| action | does | effect | takes | since |
|---|---|---|---|---|
| `open_setlist` | Open `setlist` in the engine, at entry `from` (its first playable song when not given): that song loaded as the project, the next queued (old `STUDIO_SESSION_OPEN`, `STUDIO_SET_PLAY`, `session_open`). | changes | `from`?, `setlist` | 1.0 |
| `close_setlist` | Stop and close it (old `SESSION_CLOSE`). | changes |  | 1.0 |
| `play_setlist` | Play the current song from its start, as the set: with roll-on, or an entry's segue, each song hands over to the next on the sample it ends (old `STUDIO_SET_PLAY`, `STUDIO_PLAYBACK`). | changes |  | 1.0 |
| `stop_setlist` | Stop the set: what was queued is called off. | changes |  | 1.0 |
| `next_song` | Old `SESSION_SONG_NEXT`, `STUDIO_NEXT`. | changes |  | 1.0 |
| `previous_song` | Old `SESSION_SONG_PREV`, `STUDIO_PREVIOUS`. | changes |  | 1.0 |
| `go_to_song` | Old `SESSION_SONG`'s `to`. | changes | `entry` | 1.0 |
| `vamp_section` | Play the section now playing round and round, until released. | changes |  | 1.45 |
| `release_vamp` | Leave the vamp at the section's end, and go on. | changes |  | 1.45 |
| `jump_to_section` | To the section whose region is `section`, from its first bar. | changes | `section`, `when`? | 1.45 |
| `next_section` | The section after the one now playing. | changes | `when`? | 1.45 |
| `previous_section` | The section before the one now playing. | changes | `when`? | 1.45 |
| `repeat_section` | Play this section once more, then go on. | changes |  | 1.45 |
| `skip_section` | Leave out the section after this one. | changes |  | 1.45 |
| `stop_set_at` | Stop the set on a bar line, faded out over `fade_ms` up to it (now: from now). | changes | `fade_ms`?, `when`? | 1.45 |
| `count_in` | Count `bars` bars in before the move that's queued lands; stopped, play from `bars` bars before here, counted in. | changes | `bars` | 1.45 |
| `cancel_queued` | Call off the move that's queued. | changes |  | 1.45 |
| `set_stem_mute` | Mute `stem` (a track of the song, or a folder of them) tonight, or let it be heard: kept with the setlist's entry, the song unchanged. | changes | `muted`, `stem` | 1.47 |
| `set_stem_level` | Trim `stem` by `db` (−60 to 12) on top of its fader, tonight. | changes | `db`, `stem` | 1.47 |
| `reset_stems` | Every stem of the song as the song has it. | changes |  | 1.47 |
| `start_pad` | Play the song's pad now, round and round, until it's stopped. | changes |  | 1.47 |
| `stop_pad` | Fade the pad out. | changes | `fade_ms`? | 1.47 |
| `set_pad_level` | How loud the pad is, dB (−60 to 12). | changes | `db` | 1.47 |
| `nudge_tempo` | Play the song `percent` faster (−10 to 10) from the next bar, its pitch kept: till the next song. | changes | `percent` | 1.47 |
| `reset_tempo` | Back to the song's own tempo, from the next bar. | changes |  | 1.47 |
| `set_live` | Roll-on on or off (old `SESSION_LIVE`). | changes | `on` | 1.0 |
| `hear` | Old `SESSION_HEAR`'s `by`. | changes | `by` | 1.0 |

## account

| action | does | effect | takes | since |
|---|---|---|---|---|
| `sign_in` | Sign in at the account server (old `STUDIO_SIGN_IN`), or again when the login has run out. | changes |  | 1.0 |
| `sign_out` | Sign out: Studio is the local person again. | changes |  | 1.0 |
| `switch_organisation` | Put Studio in organisation `org`, one of mine (old `STUDIO_ORG_SWITCH`). | changes | `org` | 1.0 |
| `refresh` | Ask the account server again who I am and which organisations I'm in (old `STUDIO_ACCOUNT`, `STUDIO_ORGS`). | reads |  | 1.0 |
| `create_organisation` | Make an organisation called `name`; I'm its owner (old `STUDIO_ORG_CREATE`). | changes | `name` | 1.75 |
| `invite` | Make a link that lets one person into the organisation Studio is in, as `role`, within a week (old `STUDIO_ORG_INVITE`). | changes | `role` | 1.75 |
| `join_organisation` | Join the organisation an invitation's `link` lets into (old `STUDIO_ORG_JOIN`). | changes | `link` | 1.75 |
| `remove_from_organisation` | Take the member whose account is `account` out of the organisation Studio is in (old `STUDIO_ORG_REMOVE`). | destroys | `account` | 1.75 |

## track_marks

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_track_marker` | Put a named marker on a track (old `TRACK_MARKER_ADD`). | changes | `marker`, `track` | 1.0 |
| `set_track_markers` | Put many markers on a track at once; `replace` first removes the track's markers whose names start with it, so a set written again replaces itself (old `TRACK_MARKERS_SET`). | changes | `markers`, `replace`?, `track` | 1.0 |
| `add_track_region` | Put a region on a track (old `TRACK_REGION_ADD`). | changes | `region`, `track` | 1.0 |
| `set_track_region_bounds` | Set where a track region starts and ends. | changes | `end`, `id`, `start`, `track` | 1.0 |
| `set_track_region_kind` | Change how a track region's stretch is edited. | changes | `id`, `kind`, `track` | 1.0 |
| `set_track_region_note` | Change a track region's note. | changes | `id`, `note`, `track` | 1.0 |
| `set_track_region_origin` | Approve or reject a proposed track region (or say who put it there). | changes | `id`, `origin`, `track` | 1.0 |
| `remove_track_marks` | Remove markers and regions from a track (old `TRACK_MARKS_REMOVE`). | destroys | `ids`, `track` | 1.0 |

## points_of_interest

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_point_of_interest` | Mark a place to check (old `POI_ADD`). | changes | `point` | 1.0 |
| `move_point_of_interest` | Move a point to `at` seconds. | changes | `at`, `id` | 1.0 |
| `set_point_of_interest_note` | Change what a point says to check. | changes | `id`, `note` | 1.0 |
| `set_point_of_interest_done` | Tick a point off, or open it again (old `POI_TOGGLE`, `POI_EDIT`'s `done`). | changes | `done`, `id` | 1.0 |
| `remove_points_of_interest` | Take points off the list (old `POI_REMOVE` with `ids`). | destroys | `ids` | 1.0 |
| `remove_done_points_of_interest` | Take every done point off the list (old `POI_REMOVE` with `done`). | destroys |  | 1.0 |

## comments

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_comment` | Say something about a place in the song, or answer someone (`to`). | changes | `comment` | 1.26 |
| `edit_comment` | Change the words of a comment or reply of one's own. | changes | `by`, `id`, `text` | 1.26 |
| `set_comment_done` | Tick a comment off, or open it again. | changes | `by`, `done`, `id` | 1.26 |
| `remove_comment` | Remove one's own comment or reply. | destroys | `by`, `id` | 1.26 |

## script_state

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_script_state` | Keep a value with the song, or with one of its tracks, under a section (your script's name) and a key. | changes | `key`, `section`, `track`?, `value` | 1.52 |
| `remove_script_state` | Forget a value kept with the song or a track. | destroys | `key`, `section`, `track`? | 1.52 |

## clip_grid

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_scene` | A new scene, above the row `at` (0 is the top); at the bottom when there's none. | changes | `at`?, `id`, `name`? | 1.74 |
| `rename_scene` | Give a scene another name. | changes | `id`, `name` | 1.74 |
| `move_scene` | Move a scene to the row `to`, 0 being the top. | changes | `id`, `to` | 1.74 |
| `remove_scene` | Take a scene away, and its clips with it. | destroys | `id` | 1.74 |
| `set_clip` | Fill a slot with one of its track's items: the whole of it, or `length` quarter notes from `start`. | changes | `follow`?, `item`, `length`?, `scene`, `start`?, `track` | 1.74 |
| `remove_clip` | Empty a slot. | destroys | `scene`, `track` | 1.74 |
| `set_clip_follow` | What a clip does by itself after a while; none goes round for ever. | changes | `follow`?, `scene`, `track` | 1.74 |
| `set_quantize` | Which beat launches wait for. | changes | `quantize` | 1.74 |

## clip_launch

| action | does | effect | takes | since |
|---|---|---|---|---|
| `launch_clip` | Play a clip round and round in place of what its track plays. | changes | `scene`, `track` | 1.74 |
| `launch_scene` | Launch every clip of a scene together. | changes | `scene` | 1.74 |
| `stop_track` | A track's clip stops, and the track is silent. | changes | `track` | 1.74 |
| `stop_clips` | Every clip stops. | changes |  | 1.74 |
| `back_to_arrangement` | A track plays its items on the timeline again; every track, when none is named. | changes | `track`? | 1.74 |
| `record_clip` | Record on a track into an empty slot: an ordinary recording, from the playhead on, whose take fills the slot in whole bars when it's stopped. | changes | `scene`, `track` | 1.74 |

## mix_variants

| action | does | effect | takes | since |
|---|---|---|---|---|
| `create_mix_variant_group` | Start a group: `scope` (each with what's inside it; none: the whole mix and the master) and `only` (none: every category) hold for every variant. | changes | `again`?, `id`, `name`, `note`?, `only`?, `scope`? | 1.0 |
| `add_mix_variant` | Add a variant: `from` (the mix as it stands, a snapshot, another variant) cut to the group's scope and categories, with `set` made to the copy alone. | changes | `from`?, `group`?, `id`, `measurements`?, `name`, `note`?, `set`? | 1.0 |
| `switch_mix_variant` | Put a variant on the live mix while it plays, as no undo step; the first switch begins the audition. | changes | `group`?, `to` | 1.0 |
| `rate_mix_variant` | Vote on a variant (none named: the one playing): stars 0 to 5, the group's one pick (`false` takes it back), a comment added. | changes | `comment`?, `group`?, `pick`?, `stars`?, `variant`? | 1.0 |
| `set_mix_variants_blind` | Blind on (shuffled by `seed`, the same shuffle everywhere) or off. | changes | `group`?, `on`, `seed`? | 1.0 |
| `reveal_mix_variants` | Show a blind group's mapping, keeping its labels. | changes | `group`? | 1.0 |
| `set_mix_variant_loudness` | Each variant's measured loudness (none: silent): each gets the trim down to the quietest, applied while auditioning. | changes | `group`?, `lufs` | 1.0 |
| `unmatch_mix_variants` | Stop applying the loudness trims. | changes | `group`? | 1.0 |
| `keep_mix_variant` | Keep a variant (none named: the pick, else the one playing): the mix before the audition put back silently, then the variant put on as one undo step, without its trim. | changes | `group`?, `variant`? | 1.0 |
| `end_mix_variants` | End the audition: the mix before it put back silently. | destroys | `drop`?, `group`? | 1.0 |
| `set_active_mix_variant_group` | Make a group the one next, previous and pick act on. | changes | `group` | 1.0 |
| `restore_mix_variant_group` | Keep a group as it is, at the end: what a project is built or imported with. | changes | `active`?, `group`, `id` | 1.0 |

## comp_holds

| action | does | effect | takes | since |
|---|---|---|---|---|
| `keep_comp_stretch` | Keep `start..end` comped from `take`; kept stretches it overlaps are let go. | changes | `end`, `group`, `start`, `take` | 1.0 |
| `release_comp_stretch` | Let go every kept stretch `start..end` overlaps. | changes | `end`, `group`, `start` | 1.0 |
| `set_main_take` | Make `take` the group's main take, or none. | changes | `group`, `take`? | 1.0 |

## song_key

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_key_change` | A key from `change.at` on; one already at that time is replaced. | changes | `change` | 1.0 |
| `remove_key_change` | Remove the key change at `at` seconds. | changes | `at` | 1.0 |
| `change_song_key` | Change the whole song to `root`, every change moved by the nearer interval from the song's key, each keeping its mode; spelled with sharps when `sharps`. | changes | `root`, `sharps`? | 1.0 |

## song_chart

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_chart` | The chart is `text` (what the chart editor commits as typing pauses; old `CHART_APPLY`, with the tempo and sections in the same step). | changes | `text` | 1.0 |
| `set_chart_document` | The chart as typed data is `document` (a chart typed from its text, a chart opened in Keyflow). | changes | `document` | 1.0 |
| `edit_chart_document` | `edit` done to the typed chart: one field of one thing. | changes | `edit` | 1.0 |
| `clear_chart` | The song has no chart of its own: it shows one generated from its markers. | destroys |  | 1.0 |

## light_safety

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_strobe` | The show's strobe ceiling and its "no strobes" switch. | changes | `enabled`, `max_hz` | 1.0 |
| `set_protected` | The protected fixtures, all of them, in order. | changes | `protected` | 1.0 |
| `set_movement` | Where moving heads may point, all of the limits, in order. | changes | `movement` | 1.0 |
| `set_on_stop` | What the lights do when the transport stops. | changes | `on_stop` | 1.0 |
| `set_on_stop_keeps_heads` | Whether heads stay where they point as the lights go dark on a stop (`true`), or every channel goes down together. | changes | `keep` | 1.0 |
| `panic` | Blackout, until `clear_panic`. | changes |  | 1.0 |
| `clear_panic` | End the blackout `panic` began. | changes |  | 1.0 |
| `set_venue_ceiling` | The venue's cap on the show's strobe ceiling. | changes | `hz` | 1.0 |

## effect_library

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_effect_files` | Every effect, summed up ([`EffectSummary`]). | reads |  | 1.0 |
| `read_effect_file` | One effect's Luau source ([`EffectFile`]). | reads | `name` | 1.0 |
| `create_effect_file` | A new effect from Luau source; refused if the name is taken or it doesn't load. | changes | `name`, `source` | 1.0 |
| `update_effect_file` | A new version of an effect; refused if there is none of that name or it doesn't load (the version playing stays). | changes | `name`, `source` | 1.0 |
| `list_matricks_presets` | Every MAtricks preset, summed up. | reads |  | 1.0 |
| `read_matricks_preset` | One preset's Luau source. | reads | `name` | 1.0 |
| `create_matricks_preset` | A new MAtricks preset (`return { matricks = { … } }`). | changes | `name`, `source` | 1.0 |
| `update_matricks_preset` | A new version of a preset. | changes | `name`, `source` | 1.0 |

## lighting_declared

| action | does | effect | takes | since |
|---|---|---|---|---|
| `declare` | Keep `declared`, in place of one of its id. | changes | `declared` | 1.0 |
| `undeclare` | Let go of the declaration `id`. | destroys | `id` | 1.0 |

## seek_preroll

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_for_playback` | Pre-roll a seek while only playback is heard, or not. | changes | `on` | 1.0 |
| `set_for_live_input` | Pre-roll a seek while live input is heard too, or not. | changes | `on` | 1.0 |
| `set_length` | How long, in milliseconds (0 to [`MAX_SEEK_PREROLL_MS`]). | changes | `ms` | 1.0 |

## midi_chase

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_midi_chase` | Send this where playing starts in the middle, or not. | changes | `on`, `what` | 1.42 |

## song_tracks

| action | does | effect | takes | since |
|---|---|---|---|---|
| `use_golden_template` | Go by the golden template: a renamed track takes its colours. | changes |  | 1.38 |
| `use_no_template` | Go by no template: a renamed track keeps its colour. | changes |  | 1.38 |
| `use_template` | Go by this template, kept whole in the song. | changes | `template` | 1.38 |

## palette

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_palette` | A new palette, last among them. | changes | `palette` | 1.0 |
| `replace_palette` | The palette `name` of `kind` becomes `palette` (in its place; a new name renames it, references following). | changes | `kind`, `name`, `palette` | 1.0 |
| `rename_palette` | Renamed; splits and scheme slots that name it follow. | changes | `kind`, `name`, `to` | 1.0 |
| `remove_palette` | Gone; refused while a split or a scheme's slot names it. | destroys | `kind`, `name` | 1.0 |
| `set_palette_meta` | Its about, tags and folder. | changes | `kind`, `meta`, `name` | 1.0 |
| `add_scheme` | A new scheme. | changes | `scheme` | 1.0 |
| `set_scheme_slot` | Slot `slot` of scheme `scheme` names colour palette `colour`; none: the slot goes. | changes | `colour`?, `scheme`, `slot` | 1.0 |
| `remove_scheme` | Gone (no longer in use, if it was). | destroys | `name` | 1.0 |
| `set_scheme` | The scheme whose slots are among the colours; none: no scheme. | changes | `scheme`? | 1.0 |

## desk

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_column` | A column, at `index` among them (last when past the end). | changes | `column`, `index` | 1.0 |
| `set_column` | Its name, target, family, exclusivity, tier and protection. | changes | `fields`, `id` | 1.0 |
| `remove_column` | Gone, with its entries. | destroys | `id` | 1.0 |
| `move_column` | To `index` among the columns. | changes | `id`, `index` | 1.0 |
| `add_desk_entry` | An entry of `column`, at `index` among its entries. | changes | `column`, `entry`, `index` | 1.0 |
| `set_desk_entry` | Entry `entry.id` of `column` becomes `entry`. | changes | `column`, `entry` | 1.0 |
| `remove_desk_entry` | Take an entry out of a column. | destroys | `column`, `entry` | 1.0 |
| `move_desk_entry` | To `index` among its column's entries. | changes | `column`, `entry`, `index` | 1.0 |
| `add_look` | A saved look, at `index` among them (its cells as they are). | changes | `index`, `look` | 1.0 |
| `rename_look` | Rename a look. | changes | `look`, `name` | 1.0 |
| `remove_look` | Gone, with its cells. | destroys | `look` | 1.0 |
| `record_look_cell` | `cell` stored in `look` at its energy and focus, over what was there. | changes | `cell`, `look` | 1.0 |
| `clear_look_cell` | Nothing recorded at `energy` and `focus` (it plays the nearest). | destroys | `energy`, `focus`, `look` | 1.0 |
| `set_energies` | The energy levels, calmest first; none: [`ENERGIES`]. | changes | `names` | 1.0 |
| `set_live_fx` | The tags the desk's `kind` palette selects. | changes | `kind`, `tags` | 1.0 |
| `set_look_fx` | The tags `look` adds to the `kind` palette, and those whose carriers it leaves out. | changes | `exclude`?, `include`?, `kind`, `look` | 1.0 |
| `set_effect_tags` | A library effect's tags (none: untagged). | changes | `effect`, `tags` | 1.0 |
| `set_colour_presets` | The colour presets, in order (none: made from the palettes). | changes | `presets` | 1.0 |
| `set_look_steps` | `look`'s energy steps (none: the desk's levels, evenly); cells of a step gone go with it. | changes | `look`, `steps` | 1.0 |
| `set_ignition_plan` | The song's Ignition plan, its JSON (empty: none). | changes | `plan` | 1.0 |
| `set_ignition_cues` | The song's intent cues, their JSON (empty: none). | changes | `cues` | 1.0 |

## vocal_leveling

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_leveled_item` | An item's four curves, as leveling made them (old `VOCAL_LEVEL`) or a hand on its lanes left them (old `VOCAL_RELEVEL`); the track is leveled from then on, its dials as they were or as made. | changes | `leveled`, `track` | 1.0 |
| `remove_leveled_item` | An item no longer leveled. | destroys | `item`, `track` | 1.0 |
| `set_leveler_stage` | A stage (every one when none) switched on or off and/or set to `amount_percent` (0–200). | changes | `amount_percent`?, `on`?, `stage`?, `track` | 1.0 |
| `set_leveler_expanded` | Show (or hide) the four stages as lanes under the track. | changes | `expanded`, `track` | 1.0 |
| `remove_leveler` | The track no longer leveled, its items' curves gone. | destroys | `track` | 1.0 |

## automation_items

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_pool` | A pool, with its curve. | changes | `pool` | 1.0 |
| `set_pool_points` | A pool's curve: every item of it plays the new one (old `item_curve`). | changes | `points`, `pool` | 1.0 |
| `set_pool_length` | How long a pool's curve is before it loops. | changes | `length`, `pool` | 1.0 |
| `remove_pool` | Remove a pool no item plays. | destroys | `pool` | 1.0 |
| `add_automation_item` | An item of a pool on an envelope (old `item_add`, and `AUTOMATION_ITEM`, a fresh pool or another instance of one). | changes | `item` | 1.0 |
| `move_automation_item` | An item to start at `at` (old `item_move`). | changes | `at`, `id` | 1.0 |
| `set_automation_item_bounds` | Where an item starts, how long it is and how far into its pool's curve it starts (old `item_bounds`). | changes | `at`, `id`, `length`, `offset` | 1.0 |
| `set_automation_item_loops` | Whether an item loops its curve. | changes | `id`, `loops` | 1.0 |
| `remove_automation_item` | Remove an item; its pool stays (old `item_delete`, `AUTOMATION_ITEM`'s `delete`). | destroys | `id` | 1.0 |
| `generate_pool` | A pool's curve made from a shape (an LFO, a ramp, random steps): the pool is made, or its curve replaced (every item of it follows). | changes | `generator`, `length`, `pool` | 1.0 |
| `set_automation_item_rate` | How fast an item plays its curve (a stretch). | changes | `id`, `rate` | 1.0 |
| `set_automation_item_level` | Where along the range an item's curve sits and how much it spans. | changes | `amplitude`, `baseline`, `id` | 1.0 |
| `set_automation_item_combine` | Whether an item replaces its envelope or rides on it. | changes | `combine`, `id` | 1.0 |
| `set_automation_item_muted` | Mute an item (the envelope shows through), or unmute it. | changes | `id`, `muted` | 1.0 |
| `split_automation_item` | Cut an item in two at `at`: the second part, `new_id`, goes on where the first stops in the curve. | changes | `at`, `id`, `new_id` | 1.0 |
| `duplicate_automation_item` | Another of an item at `at`: of the same pool (edited together), or, with `new_pool`, of its own copy of the curve. | changes | `at`, `id`, `new_id`, `new_pool`? | 1.0 |
| `unpool` | Give an item its own copy of its pool's curve, as `new_pool`. | changes | `id`, `new_pool` | 1.0 |
| `move_automation_item_to_envelope` | Move an item onto another envelope (its curve must fit that range). | changes | `envelope`, `id` | 1.0 |

## live_tracks

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_track_render_live` | Keep `track` rendered live always, or let it render ahead when nothing plays it. | changes | `live`, `track` | 1.0 |

## note_map

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_note_names` | The whole map, in place of the one there was. | changes | `map`, `owner` | 1.34 |
| `clear_note_names` | No map of its own. | destroys | `owner` | 1.34 |
| `add_note_name` | One more row, at `at` from the top (none: the last); the first makes the map. | changes | `at`?, `owner`, `row` | 1.34 |
| `set_note_name` | A row as `value` says, where it was. | changes | `owner`, `row`, `value` | 1.34 |
| `move_note_name` | A row `to` that many from the top. | changes | `owner`, `row`, `to` | 1.34 |
| `remove_note_name` | A row gone; its notes stay. | destroys | `owner`, `row` | 1.34 |

## effects

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_block` | Put a block in a layer at place `at` (0 is first; the end when not given). | changes | `at`?, `block`, `layer`, `owner` | 1.0 |
| `remove_block` | Take a block out; the macro targets on it go too. | destroys | `block`, `layer`, `owner` | 1.0 |
| `move_block` | Move a block to place `to`, in its layer or into `to_layer` (where it leaves its module). | changes | `block`, `layer`, `owner`, `to`, `to_layer`? | 1.0 |
| `replace_block` | Put another processor in a block's place, named `name` (empty: its kind's): its id, place, phase, module, bypass and wet stay; its settings, state, analysis and the macro targets on it go. | changes | `block`, `kind`, `layer`, `name`?, `owner`, `state`? | 1.0 |
| `rename_block` | The name shown on a block (empty: its kind's). | changes | `block`, `layer`, `name`, `owner` | 1.0 |
| `bypass_block` | Switch a block off, or on. | changes | `block`, `bypass`, `layer`, `owner` | 1.0 |
| `set_block_unloaded` | Unload a block, or load it again (a track effect's "offline"). | changes | `block`, `layer`, `owner`, `unloaded` | 1.0 |
| `set_block_wet` | How much of a block is heard: 0 dry to 1 all of it. | changes | `block`, `layer`, `owner`, `wet` | 1.0 |
| `set_modulation` | Swing one of a block's parameters while it plays, by a wave, a pattern or a follower: `route` is added, or takes the place of the one with its id. | changes | `block`, `layer`, `owner`, `route` | 1.41 |
| `remove_modulation` | Take a block's modulation route away, and those that moved its depth. | changes | `block`, `id`, `layer`, `owner` | 1.41 |
| `set_block_algorithm` | Run another of the block's family's algorithms (`None`: the default). | changes | `algorithm`?, `block`, `layer`, `owner` | 1.0 |
| `set_block_face` | Show the block through another of its views: a face package's id (`fts.comp.la2a-gray`), or `None` for its Pro, the complete one. | changes | `block`, `face`?, `layer`, `owner` | 1.0 |
| `set_block_parameter` | Set one parameter, a plain value in its own units. | changes | `block`, `layer`, `owner`, `parameter`, `value` | 1.0 |
| `reset_block_parameter` | Let go of the value set on a parameter: its default applies again. | changes | `block`, `layer`, `owner`, `parameter` | 1.0 |
| `set_block_state` | Load a state into a block (a hosted plug-in's own): the values set over the old one go. | changes | `block`, `layer`, `owner`, `state`? | 1.0 |
| `edit_block` | One undoable panel gesture, optionally saving editor state with its values. | changes | `block`, `changes`, `editor`?, `layer`, `owner` | 1.0 |
| `set_block_key` | The layer a block listens to (a gate's key, a sample's hits). | changes | `block`, `key`?, `layer`, `owner` | 1.0 |
| `set_block_asset` | The file a block needs (a NAM capture, a cab IR). | changes | `asset`?, `block`, `layer`, `owner` | 1.0 |
| `set_block_text` | One of the words a block keeps: what band 3 of an EQ is called (`name_3`), the instrument its regions are named for (`profile`: `kick`, `lead-vocal`). | changes | `block`, `key`, `layer`, `owner`, `text`? | 1.26 |
| `set_block_phase` | The mix phase a block belongs to (`None`: outside the mix method). | changes | `block`, `layer`, `owner`, `phase`? | 1.0 |
| `set_block_analysis` | An offline block's analysis, as it landed (`None`: forgotten). | changes | `analysis`?, `block`, `layer`, `owner` | 1.0 |
| `mark_analysis_stale` | The audio arriving changed over `range`: every analysed offline block of `layer` (or only `block`) is stale there. | changes | `block`?, `layer`, `owner`, `range` | 1.0 |
| `create_module` | Group blocks of a layer into a new module. | changes | `blocks`, `layer`, `module`, `name`, `owner` | 1.0 |
| `set_block_module` | Put a block in a module, or take it out of its own (`None`). | changes | `block`, `layer`, `module`?, `owner` | 1.0 |
| `ungroup_module` | Undo a module: its blocks stay where they are, in no module. | changes | `layer`, `module`, `owner` | 1.0 |
| `remove_module` | Take a module out with its blocks. | destroys | `layer`, `module`, `owner` | 1.0 |
| `rename_module` | Rename a module. | changes | `layer`, `module`, `name`, `owner` | 1.0 |
| `bypass_module` | Switch every block of a module off, or on. | changes | `bypass`, `layer`, `module`, `owner` | 1.0 |
| `move_module` | Move a module's blocks, together and in their order, to place `to` among the layer's other blocks. | changes | `layer`, `module`, `owner`, `to` | 1.0 |
| `add_layer` | Put a layer in the chain at place `at` (the end when not given). | changes | `at`?, `layer`, `owner` | 1.0 |
| `remove_layer` | Take a layer out, with its blocks and the macro targets on them. | destroys | `layer`, `owner` | 1.0 |
| `rename_layer` | Rename a layer, and every reference to it (routing, sends, keys, pieces, macro targets). | changes | `layer`, `name`, `owner` | 1.0 |
| `move_layer` | Move a layer to place `to` (0 is first). | changes | `layer`, `owner`, `to` | 1.0 |
| `set_layer_gain` | Set a layer's gain, in dB (0 leaves it as it is). | changes | `gain_db`, `layer`, `owner` | 1.0 |
| `mute_layer` | Mute a layer, or let it sound. | changes | `layer`, `mute`, `owner` | 1.0 |
| `set_layer_form` | Show a layer's blocks in another form (a pedalboard, a rack, a strip: a form factor's id), or the view's own choice (`None`). | changes | `form`?, `layer`, `owner` | 1.0 |
| `set_layer_output` | Where a layer goes: into layer `to`, or (`None`) to output channel pair `output`. | changes | `layer`, `output`?, `owner`, `to`? | 1.0 |
| `add_layer_send` | Copy a layer into another, beside where it goes. | changes | `layer`, `owner`, `send` | 1.0 |
| `remove_layer_send` | Stop a layer's send to `to`. | destroys | `layer`, `owner`, `to` | 1.0 |
| `set_layer_trigger` | Detect hits on a layer's input, or stop (`None`). | changes | `layer`, `owner`, `trigger`? | 1.0 |
| `set_layer_notes` | Which notes reach a layer's blocks, and how it plays them: its keys and strengths with their fades, its octave, its channel. | changes | `layer`, `notes`, `owner` | 1.23 |
| `bypass_phase` | Switch a phase of a layer off, all its blocks and its make-up. | changes | `bypass`, `layer`, `owner`, `phase` | 1.0 |
| `set_phase_makeup` | A phase's gain-neutral make-up. | changes | `gain_db`, `layer`, `owner`, `phase` | 1.0 |
| `bypass_chain` | Switch the whole chain off, or on. | changes | `bypass`, `owner` | 1.0 |
| `rename_chain` | Rename the chain. | changes | `name`, `owner` | 1.0 |
| `replace_chain` | Put another chain in its place, whole. | changes | `chain`, `owner` | 1.0 |
| `add_macro` | A new macro knob, at 0, moving nothing yet. | changes | `name`, `owner` | 1.0 |
| `remove_macro` | Take a macro away; what it moved stays where it is. | destroys | `name`, `owner` | 1.0 |
| `rename_macro` | Rename a macro. | changes | `name`, `owner`, `to` | 1.0 |
| `assign_macro` | Let a macro move a block's parameter. | changes | `name`, `owner`, `target` | 1.0 |
| `unassign_macro` | Stop a macro moving a parameter. | changes | `block`, `lane`, `name`, `on`?, `owner`, `param` | 1.0 |
| `set_macro` | Turn a macro: each target it sets follows. | changes | `name`, `owner`, `value` | 1.0 |
| `put_macro` | Put a macro in whole, with what it moves: in the place of the one of that name, or as a new one at `at` (the end when not given). | changes | `at`?, `knob`, `owner` | 1.26 |
| `move_macro` | Move a macro to place `to` (0 is first). | changes | `name`, `owner`, `to` | 1.26 |
| `set_macro_set` | Choose which macros the chain is offered beside its own. | changes | `owner`, `set` | 1.26 |

## effects_move

| action | does | effect | takes | since |
|---|---|---|---|---|
| `move_block_to_chain` | Move a block out of its chain into another owner's, its settings kept. | changes | `at`?, `block`, `layer`?, `owner` | 1.0 |

## effects_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `get_chain` | An owner's chain (old `SIGNAL_CHAIN`). | reads | `owner` | 1.0 |
| `get_block` | One block (old `signal_block`). | reads | `block`, `layer`, `owner` | 1.0 |
| `get_block_analysis` | An offline block's analysis, if it has one (old `SIGNAL_ANALYSIS`). | reads | `block`, `layer`, `owner` | 1.0 |
| `list_chains` | Every owner's chain: what an editor showing the whole kit reads (old `SIGNAL_SESSION`). | reads |  | 1.0 |

## analysis

| action | does | effect | takes | since |
|---|---|---|---|---|
| `analyze_block` | Analyse an offline block over the audio arriving at it, and keep the result in its chain. | changes | `block`, `layer`, `owner`, `range`?, `settings`? | 1.0 |

## project_export

| action | does | effect | takes | since |
|---|---|---|---|---|
| `export_project` | What to export. | reads | `format`?, `name`? | 1.0 |

## signal_live

| action | does | effect | takes | since |
|---|---|---|---|---|
| `get_state` | The window now: the set's songs (number, title, sections), where the set is (song, section and its patch), the rig (loaded or not, its profile and device) and the patch playing. | reads |  | 1.0 |
| `get_profile` | A profile's stacks and their patches (each one's name and id) and switches (none: the one the rig plays, or will on Load, and the patch playing). | reads | `profile`? | 1.0 |
| `get_cues` | A song's cues: its sections in order and the patch each plays (none: the song the set is on). | reads | `song`? | 1.0 |
| `choose_song` | Go to a song of the set (its number or title) and play its first section's patch. | changes | `song` | 1.0 |
| `step_section` | One section on (or `back`), as the pedal's step switch: past a song's last section is the next song's first. | changes | `back`? | 1.0 |
| `go_to_section` | Go to a section of a song (none: the song the set is on), by its number or name (`nth`: which of that name, from 1), and play its patch. | changes | `nth`?, `section`, `song`? | 1.0 |
| `play_patch` | Play a patch of the loaded rig now, by its name or id (`stack/patch` or the patch's own id), as a press on the screen would. | changes | `patch` | 1.0 |
| `load_rig` | Load the rig (the sound card opens and the profile plays), as Load. | changes |  | 1.0 |
| `unload_rig` | Unload the rig (the sound stops), as Unload. | changes |  | 1.0 |
| `play_from` | Play the rig from a MIDI input of this computer (its name in the state's `keyboards`), or not; kept. | changes | `on`, `port` | 1.0 |
| `edit_cues` | Change one section of a song's cues (its patch, its name, one added, taken out or moved), saved to the cue sheet (`cues.json` in Signal's home, the file before it kept). | changes | `edit`, `song` | 1.0 |
| `set_song_cues` | Rewrite one song's cues whole (a song with none yet, or all of it at once): every section in order and the patch it plays, saved as an edit is. | changes | `cues`, `song` | 1.0 |
| `auto_patches` | Automated patch changes on or off (none: read them), as the top bar's switch. | changes | `now`?, `on`? | 1.0 |
| `get_changes` | A song's patch changes as the followed show plays them (none: the song the set is on): each change point in time order, its section (and which of that name), its bar and second in the song, and the patch, from the song document's sections and the cue sheet. | reads | `song`? | 1.0 |
| `get_tempo` | The tempo the rig's synced delays play at and where it came from (the followed show's, else the song document's tempo map at the section the set is on), and the playing patch's synced delays: each one's note value and time. | reads |  | 1.0 |
| `profile_put_patch` | Profile `profile` (made when there's none) gets patch `patch` on stack `stack` (made when there's none, coloured `colour`): profile `from.profile`'s patch `from.patch` (name or id), copied whole with its blocks and macros, then each module preset of `modules` (`"<module>/<preset>"`, Signal's library: `"Time/Rhythmic · Eighth"`) laid on it. | changes | `bypass`?, `colour`?, `from`, `modules`?, `patch`, `profile`, `simple`?, `stack` | 1.0 |
| `profile_set_switches` | Profile `profile`'s footswitches: up to five on the main row (tapped) and five on the hold row, each a stack's name, `tap`, `tuner`, `song`, `toggle <name>=<block>` or `` (none). | changes | `hold`?, `main`, `profile` | 1.0 |
| `profile_remove` | Profile `profile`'s stack `stack` taken away, or only its patch `patch`. | destroys | `patch`?, `profile`, `stack` | 1.0 |
| `profile_edit` | Profile `profile` built as the screen's Build view builds it: one edit of its stacks and patches ([`StackEdit`]), with that edit's rule. | changes | `edit`, `profile` | 1.0 |
| `profile_new` | A new profile `profile`, from `from` (the factory rig, empty, or a copy of a profile), kept beside the others (refused when the name is taken). | changes | `from`, `profile` | 1.0 |
| `module_preset_rename` | Module `module`'s preset `preset` named `to` (refused when `to` is taken). | changes | `module`, `preset`, `to` | 1.0 |
| `module_preset_delete` | Module `module`'s preset `preset` deleted (its file kept aside). | destroys | `module`, `preset` | 1.0 |
| `choose_rig` | The rig plays profile `profile` (loaded in place of the one playing, and remembered for the next start), as the rig chooser does. | changes | `profile` | 1.0 |
| `get_macros` | The playing patch's macros (the macro bar's knobs, in its order): each one's name, where it is (0 to 1) and the block parameters it moves, each between the values it takes at 0 and at 1. | reads |  | 1.0 |
| `set_live_macro` | Turn macro `name` (any case) of the playing patch to `value` (0 to 1), as the macro bar does: every parameter it moves, on the rig and saved in the profile. | changes | `name`, `value` | 1.0 |
| `profile_simplify` | Every patch of profile `profile` made simple: gate → captures → reverb → delay → chorus, every compressor and limiter bypassed. | changes | `profile` | 1.0 |
| `profile_set_level` | Profile `profile`'s patch `patch` played `gain_db` louder or quieter at its output (its last lane's gain): matching patches' levels. | changes | `gain_db`, `patch`, `profile` | 1.0 |
| `profile_check` | Profile `profile` checked for a show, every patch: a delay, reverb or chorus all wet, feedback near runaway, a compressor or limiter on, a delay in ms that isn't a slap, two amps at once; each patch's links and captures. | reads | `profile` | 1.0 |
| `module_preset_save` | A module preset saved to Signal's library (`presets/modules/<module>/ <preset>.json`, over one of that name): blocks `blocks` (ids) of profile `from.profile`'s patch `from.patch`, each with `set`'s values (`{block: {param: value}}`) and `on` (`{block: true\|false}`) laid on. | changes | `blocks`, `from`, `module`, `on`?, `preset`, `set`? | 1.0 |
| `module_preset_set` | A module preset of the library changed: block `block`'s values `params` laid on, and on or off (`on`); saved over itself. | changes | `block`, `module`, `on`?, `params`?, `preset` | 1.0 |
| `song_override` | A song's overrides of its profile's sounds (none: the song the set is on), kept with it in the cue sheet: read, set or reverted, song- wide or for one scene; heard now when the song is on. | changes | `change`, `song`? | 1.0 |

## presets

| action | does | effect | takes | since |
|---|---|---|---|---|
| `save_block_preset` | Keep a block, with its settings, as a preset. | changes | `block`, `id`, `layer`, `name`, `owner` | 1.0 |
| `save_module_preset` | Keep a module and its blocks as a preset. | changes | `id`, `layer`, `module`, `name`, `owner` | 1.0 |
| `save_layer_preset` | Keep a layer, with its blocks and modules, as a preset. | changes | `id`, `layer`, `name`, `owner` | 1.0 |
| `save_chain_preset` | Keep an owner's whole chain as a preset. | changes | `id`, `name`, `owner` | 1.0 |
| `load_block_preset` | A block preset into an existing block. | changes | `block`, `id`, `layer`, `owner` | 1.0 |
| `load_module_preset` | A module preset as a new module `module` of `layer`, at place `at` among its blocks (the end when not given). | changes | `at`?, `id`, `layer`, `module`, `owner` | 1.0 |
| `load_layer_preset` | A layer preset into an existing layer. | changes | `id`, `layer`, `owner` | 1.0 |
| `load_chain_preset` | A chain preset in place of the chain. | changes | `id`, `owner` | 1.0 |
| `rename_preset` | Rename a preset. | changes | `id`, `name` | 1.0 |
| `delete_preset` | Take a preset out of the library. | destroys | `id` | 1.0 |

## transport_preferences

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_stop_behaviour` | Choose what Stop does with the cursor (old `SESSION_STOP_BEHAVIOUR`). | changes | `behaviour` | 1.0 |
| `set_keep_playing` | Choose whether playback continues past the song end. | changes | `on` | 1.0 |

## room

| action | does | effect | takes | since |
|---|---|---|---|---|
| `create_room` | Make a room for an organization (old `ROOM_CREATE`). | changes | `id`, `name`, `org` | 1.0 |
| `lead_room` | Lead a room from the device at `live.endpoint` (old `ROOM_LEAD`). | changes | `live`, `room`, `take`? | 1.0 |
| `stop_leading_room` | The leader leaves: nobody leads it, and its link opens its setlist to practise. | changes | `endpoint`, `room` | 1.0 |
| `load_into_room` | Load a setlist or a lone session into a room its leader leads (old `ROOM_LOAD`): everyone in it opens it too, and it becomes the room's setlist. | changes | `endpoint`, `loaded`, `room` | 1.0 |
| `guest_came` | A guest's device came, by the endpoint it proved: one more visit, or a new guest. | changes | `at_ms`, `guest`, `room` | 1.0 |

## listen

| action | does | effect | takes | since |
|---|---|---|---|---|
| `listen` | Render a stretch, a few seconds at best, and measure each point: a track before its effects, between any two, after them, or after its fader. | reads |  | 1.0 |
| `listen_hits` | A drum's hits cut out of the mix where they play, at the drum's folder (`sum`) and at each mic: level, attack, and how long the low note, the body and the attack each ring, ms to 20 dB down, followed for up to 8 s but never into the next hit. | reads |  | 1.0 |
| `align_mics` | LISTEN_ALIGN, without `apply`. | reads |  | 1.0 |
| `measure_mix` | Render a stretch of the whole mix and measure each of `tracks`, and the master: loudness (LUFS), true peak (dBTP), crest and spectrum, after the fader unless `post_fader` is false. | reads |  | 1.0 |
| `compare` | Whether a change helps: a stretch before and after `change`, both at the same loudness. | reads | `change`?, `exact`?, `inline`?, `short`?, `source`?, `span` | 1.29 |
| `trace_sound` | What's between tracks' sounds and the master, added up, read off the song at one time: every gain (trim, EQ output, sends, faders with their automation, folders and buses) and one curve of every EQ on the way, with each one's share; the other layers of the same drum beside it, and the ranges several EQs boost or cut together. | reads | `alone`?, `at`?, `tracks` | 1.80 |
| `compare_sounds` | Two of the song, an export and any sound file, lined up in time and at the same loudness: what differs in words first, then loudness, tone in thirds of an octave, width, mono and punch (how far the hits stand out), overall and in each section. | reads | `a`?, `b`, `sections`?, `short`?, `span`? | 1.76 |
| `measure_sections` | Each of the song's sections (its regions): how loud, whether it's one of the loud ones, and whether it's sung. | reads |  | 1.0 |
| `render_points` | Write what's heard at each point over a stretch to a file of its own, for a person to listen to: 48 kHz, 32-bit float, stereo WAV, with its loudness. | reads |  | 1.0 |
| `render_mix` | Renders files and answers once they're written, which takes minutes for a long song: [`ListenAction::StartRender`] answers at once and says how far it is. | reads |  | 1.0 |
| `open_live_tap` | LISTEN_LIVE `on: true`. | reads | `keep_s`?, `point` | 1.0 |
| `close_live_tap` | LISTEN_LIVE `on: false`. | reads | `point` | 1.0 |
| `read_live_taps` | LISTEN_LIVE_READ. | reads |  | 1.0 |
| `read_listen_cache` | LISTEN_CACHE with nothing set. | reads |  | 1.0 |
| `set_listen_cache_limit` | LISTEN_CACHE `limit_mb`: none or 0 is the default again. | reads | `limit_mb`? | 1.0 |
| `forget_listen_cache` | LISTEN_CACHE `forget: true`. | reads |  | 1.0 |
| `read_track_samples` | TRACK_SAMPLES. | reads |  | 1.0 |
| `read_track_peaks` | AUDIO_PEAKS. | reads |  | 1.0 |
| `analyze_song` | A song's analysis for agents, from its items' files: [`crate::AnalyzeSong`]. | reads |  | 1.0 |
| `analyze_setlist` | Every song of a setlist analysed as [`ListenAction::AnalyzeSong`] does, in the background, and kept beside each song: a job, its progress in songs. | reads | `setlist`? | 1.0 |
| `start_render` | A render started in the background (what the Render window starts): its report straight away, then [`ListenAction::ReadRender`] as it goes. | reads |  | 1.0 |
| `read_render` | A render's report: the latest (`id` none) or that one. | reads | `file`?, `id`?, `series`? | 1.0 |
| `cancel_render` | Stop a render between blocks: the file being written is left unwritten. | reads | `id` | 1.0 |
| `list_renders` | The renders this engine has made, newest first, then those kept beside the song's files from before (each with where it's kept, `saved`, to open it by), all without series. | reads |  | 1.0 |
| `open_render` | A render's report as it was kept beside its files (`saved`, from the song's folder): a render from before, opened again. | reads | `path` | 1.0 |
| `export_render_page` | A render's statistics as a page, written beside its files (from the song's folder): the latest render's, that one's, or a kept one's. | reads | `id`?, `path`? | 1.0 |
| `album` | Prepare, measure or audition a set's album, without changing the session. | reads | `command` | 1.16 |
| `audition` | Something heard before it's kept: a file, a preset, a plug-in, on this machine's own output. | reads | `command` | 1.50 |
| `start_bounce` | A bounce started in the background: a song's mix and stems, or a whole set's songs, each file with its loudness and true peak. | reads |  | 1.15 |
| `read_bounce` | A bounce's report: the latest, or that one. | reads | `id`?, `within`? | 1.15 |

## streaming

| action | does | effect | takes | since |
|---|---|---|---|---|
| `read_streams` | SESSION_STREAMS: every streamed song (or `song` alone), each with its `top` least arrived recordings (all when none). | reads | `song`?, `top`? | 1.0 |
| `read_stream_quality` | SESSION_STREAM_QUALITY with nothing given. | reads |  | 1.0 |
| `set_stream_quality` | SESSION_STREAM_QUALITY. | changes | `quality` | 1.0 |
| `load_multitracks` | SESSION_MULTITRACKS: hear every streamed song by its stems. | changes |  | 1.0 |
| `prepare_for_sharing` | SESSION_PREPARE. | changes |  | 1.0 |

## media_finding

| action | does | effect | takes | since |
|---|---|---|---|---|
| `find_missing` | Look for every file the song names that isn't there: in `folder`, or beside the song and in the songs' folders next to it. | changes | `dry_run`?, `folder`? | 1.0 |

## plugin_query

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_effects` | FX_LIST: the effects on a track, in chain order. | reads | `track` | 1.0 |
| `list_effect_parameters` | FX_PARAMS: the parameters of the effect in `slot`: what each is at, how far it goes, its unit, its default and (one of ours) what it does. | reads | `changed`?, `choices`?, `filter`?, `slot` | 1.0 |
| `describe_effect` | What an effect of ours can be set to, in the song or not: each setting's id, what it does, its lowest, highest, unit, default and the names of its choices. | reads | `effect`, `filter`? | 1.78 |
| `list_effect_kinds` | The kinds of effect of our own, as `describe_effect` and `effects.add_block` call them. | reads |  | 1.78 |
| `reload_plugin` | FX_RELOAD: swap every instance of a rebuilt bundle, in place, for one of the new build, each keeping its state, place, switches and values, while the transport runs. | changes | `path` | 1.0 |
| `open_editor` | Open the editor window of the plug-in in `slot` (a sandboxed one's in its own process). | changes | `slot` | 1.0 |
| `close_editor` | Close the editor window of the plug-in in `slot`. | changes | `slot` | 1.0 |

## mix_check

| action | does | effect | takes | since |
|---|---|---|---|---|
| `check_mix` | List what in the mix is silent, doubled, left over or wrongly routed. | reads | `intended`?, `listen`?, `tracks`? | 1.84 |

## effect_settings

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_effect_settings` | Set settings of one of our own effects, as one undo step: all of them or, when one is refused, none. | changes | `settings`, `slot` | 1.78 |
| `key_from` | Key an effect from another track, as one undo step: what its insert's "Key from" does. | changes | `band`?, `from`, `slot` | 1.79 |
| `release_key` | Let an effect listen to itself again, as one undo step: its key off, and the send that fed it taken off when nothing else hears it. | changes | `band`?, `slot` | 1.79 |

## workspace

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_mode` | Put the window in a mode. | changes | `mode` | 1.0 |
| `set_phase` | Put a mode (Edit when left out) in one of its phases. | changes | `mode`?, `phase` | 1.0 |
| `set_arranging` | Arrange panels, or stop. | changes | `on` | 1.0 |
| `set_docks_hidden` | Hide every edge dock (the centre stays), or bring back the ones hidden as they were. | changes | `hidden` | 1.0 |
| `set_edge_size` | An edge dock's thickness, logical px. | changes | `side`, `size` | 1.0 |
| `set_edge_shown` | An edge dock open, collapsed to a rail, or hidden. | changes | `shown`, `side` | 1.0 |
| `set_form_class` | The window is now this shape (a device turned round, a window resized). | changes | `form` | 1.0 |
| `set_theme` | Draw the window in a theme, or (none) the default. | changes | `theme`? | 1.0 |
| `recall_screenset` | Show a screenset. | changes | `screenset` | 1.0 |
| `save_screenset` | Keep the window's layout in the screenset on show, for this form class. | changes |  | 1.0 |
| `save_screenset_as` | Keep the window's layout as a new screenset, named (else numbered), and show it. | changes | `id`, `name`? | 1.0 |
| `restart_stage3d` | Start the 3D stage's viewer again (the pane's Restart button). | changes |  | 1.0 |
| `toggle_settings` | Settings shown or hidden (⌘,); with a `section` (`audio`, `midi`), shown on it (⌘⇧, is Audio's). | changes | `section`? | 1.0 |

## dock

| action | does | effect | takes | since |
|---|---|---|---|---|
| `move_panel` | Move a panel to a place. | changes | `panel`, `place` | 1.0 |
| `attach_panel` | Attach a panel beside another, on `side`, `px` thick. | changes | `beside`, `panel`, `px`, `side` | 1.0 |
| `open_panel` | A new panel of `kind`, where the kind lives. | changes | `kind` | 1.0 |
| `duplicate_panel` | A copy of a panel, named `copy`, split off to its right. | changes | `copy`, `panel` | 1.0 |
| `close_panel` | Close a panel. | changes | `panel` | 1.0 |
| `show_panel` | Make a panel the one its stack shows. | changes | `panel` | 1.0 |
| `maximize_panel` | A panel filling the window, or back. | changes | `panel` | 1.0 |
| `toggle_panel_kind` | Open a panel of `kind` where it lives when the window shows none, else close every one it shows. | changes | `kind` | 1.0 |
| `set_stack_chrome` | Show or hide a stack's tab strip. | changes | `chrome`, `stack` | 1.0 |
| `set_split_share` | Where a divider sits. | changes | `share`, `split` | 1.0 |
| `set_float_bounds` | Where a floating window is and how big. | changes | `bounds`, `float` | 1.0 |

## windows

| action | does | effect | takes | since |
|---|---|---|---|---|
| `note_window` | A window (by its name, `main` by default) took a window action. | changes | `window` | 1.0 |
| `target_window` | Send window actions to this window; empty or left out: whichever takes them first. | changes | `window`? | 1.0 |

## arrangement

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_item_style` | Draw the arrangement's items in this style. | changes | `style` | 1.0 |
| `set_page` | Frame a page, or stop paging. | changes | `page`? | 1.0 |
| `arm_tool` | The arrangement's pointer is tool `tool` (`fts.zoom`, `fts.arrange`, a tool of yours, by id) until another is armed: what a held key arms (`z`, the zoom tool), and lets go of. | changes | `tool` | 1.0 |

## audio_editor

| action | does | effect | takes | since |
|---|---|---|---|---|
| `zoom_in` | Closer, about the playhead or the middle. | changes |  | 1.0 |
| `zoom_out` | Further out. | changes |  | 1.0 |
| `lanes_taller` | Every mic's lane taller. | changes |  | 1.0 |
| `lanes_shorter` | Every mic's lane shorter. | changes |  | 1.0 |
| `waves_taller` | The waves drawn taller in their lanes. | changes |  | 1.0 |
| `waves_shorter` | The waves drawn shorter in their lanes. | changes |  | 1.0 |
| `fit_all` | All of it on show. | changes |  | 1.0 |
| `fit_selection` | The picked slices on show. | changes |  | 1.0 |
| `switch_sides` | The edit heard and shown, or the recording under it. | changes |  | 1.0 |
| `find_hits` | The hits of every drum, found. | changes |  | 1.0 |
| `next_hit` | The hit after picked, and gone to. | changes |  | 1.0 |
| `previous_hit` | The hit before picked, and gone to. | changes |  | 1.0 |
| `pick_all_hits` | Every hit picked. | changes |  | 1.0 |
| `pick_none` | Nothing picked. | changes |  | 1.0 |
| `delete_hits` | The picked hits' markers taken away; their sound stays. | destroys |  | 1.0 |
| `lock_hits` | Kept by every search from now on; or, all of them kept already, not. | changes |  | 1.0 |
| `nudge_earlier` | The picked hits' markers 1 ms earlier. | changes |  | 1.0 |
| `nudge_later` | The picked hits' markers 1 ms later. | changes |  | 1.0 |
| `nudge_far_earlier` | The picked hits' markers 10 ms earlier. | changes |  | 1.0 |
| `nudge_far_later` | The picked hits' markers 10 ms later. | changes |  | 1.0 |
| `tool_pointer` | The pointer in hand: picks, and moves hits, edges and fades. | changes |  | 1.0 |
| `tool_slice` | The slicing tool in hand. | changes |  | 1.0 |
| `tool_slip` | The slipping tool in hand. | changes |  | 1.0 |
| `tool_trim` | The trimming tool in hand. | changes |  | 1.0 |
| `tool_fade` | The fading tool in hand. | changes |  | 1.0 |
| `slice_here` | Every mic cut at the picked hits, else at the playhead. | changes |  | 1.0 |
| `fill_shown_gaps` | The gaps between the shown slices filled. | changes |  | 1.0 |
| `quantise_bar` | The quantise bar, opened or put away. | changes |  | 1.0 |
| `quantise` | What the quantise bar says, done. | changes |  | 1.0 |
| `judge_list` | The list of places worth a listen, opened or put away. | changes |  | 1.0 |
| `next_place` | The next of those places, heard. | changes |  | 1.0 |
| `previous_place` | The one before, heard. | changes |  | 1.0 |
| `accept_place` | The place heard kept as it is. | changes |  | 1.0 |
| `put_back_place` | The place heard put back as recorded. | changes |  | 1.0 |
| `other_line` | The hit heard sent to the other line it could belong on. | changes |  | 1.0 |

## audio_editor_view

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_edit_tool` | The tool in hand. | changes | `tool` | 1.0 |
| `set_item_line` | Which of the items' envelopes the level and draw tools shape. | changes | `line` | 1.33 |
| `show_takes` | A track's take lanes shown under what it plays, to swipe takes into its comp, or put away. | changes | `on` | 1.33 |
| `set_drawn` | Recordings drawn as waveforms, as their frequencies over time, or both. | changes | `drawn` | 1.35 |
| `set_spectral_range` | The frequencies drawn, and how quiet the quietest is. | changes | `range` | 1.35 |
| `open_folder` | A folder's tracks shown together; none: the selected item's. | changes | `folder`? | 1.0 |
| `set_track_alone` | Edit a track on its own, or with its group again. | changes | `alone`, `track` | 1.0 |
| `set_quantise` | What the quantise bar is set to; its preview follows. | changes | `quantise` | 1.0 |
| `show_quantise` | The quantise bar open, its moves drawn, or put away. | changes | `on` | 1.0 |
| `show_judge` | The list of places worth a listen open, or put away. | changes | `on` | 1.0 |
| `set_audition_loop` | Whether a place heard plays round until stopped. | changes | `on` | 1.0 |
| `set_view_follow` | Whether the view turns its page with the playhead. | changes | `on` | 1.0 |

## midi_editor

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_midi_grid` | The grid, in ticks (the tool bar's divisions: 3840 a bar of 4/4, 240 a sixteenth, 320 an eighth-note triplet). | changes | `ticks` | 1.0 |
| `set_midi_snap` | Snapping on or off. | changes | `on` | 1.0 |
| `toggle_midi_snap` | Snapping on when off, off when on (the tool bar's Snap button). | changes |  | 1.0 |
| `show_midi_lane` | The controller lane `index` shown (from 0, in the editor's order), alone. | changes | `index` | 1.0 |
| `next_midi_lane` | The next controller lane shown, the first after the last; with lanes chosen, the top one put under the others. | changes |  | 1.0 |
| `set_midi_lanes` | These lanes shown under the velocities, top first, each as tall as it says; none: the item's first. | changes | `lanes`? | 1.34 |
| `set_midi_camera` | The roll looking where `camera` says; none: fitted to the notes. | changes | `camera`? | 1.0 |
| `set_midi_tool` | The tool in hand. | changes | `tool` | 1.34 |
| `hold_midi_tool` | A tool over the one in hand while its key is down; none: let go. | changes | `tool`? | 1.34 |
| `set_midi_panel` | The panel open under the tool bar; none: closed, its preview gone. | changes | `panel`? | 1.34 |
| `set_midi_dial` | A dial turned to `value`, on its step; none: where it starts. | changes | `dial`, `value`? | 1.34 |
| `set_midi_groove` | The feel quantise goes by; none: the grid. | changes | `groove`? | 1.34 |
| `keep_midi_preset` | The panel's dials as they are, kept under `name` (over one of that name there); no name: what they say. | changes | `name`?, `panel` | 1.34 |
| `recall_midi_preset` | A kept panel opened, its dials as they were kept. | changes | `name`, `panel` | 1.34 |
| `forget_midi_preset` | A kept panel's settings gone; the panel's dials stay as they are. | changes | `name`, `panel` | 1.34 |
| `fold_midi_rows` | A group of named rows put away under its header, or opened; neither said: the other way. | changes | `folded`?, `group` | 1.34 |
| `choose_midi_row` | The row the panel's names are for; none: no row. | changes | `row`? | 1.34 |
| `type_midi_row` | Which of the chosen row's names is being typed; none: done. | changes | `text`? | 1.34 |
| `focus_midi_item` | The open item in front, the one edited; none: the first open. | changes | `item`? | 1.34 |
| `show_midi_item` | An open item drawn behind the one in front, or not; neither said: the other way. | changes | `item`, `shown`? | 1.34 |
| `lock_midi_item` | An open item kept from being edited with the others, or by a press on its notes; neither said: the other way. | changes | `item`, `locked`? | 1.34 |
| `set_midi_cursor` | The edit cursor put somewhere: where a key writes, and selects from; none: back at the item's start. | changes | `cursor`? | 1.40 |
| `hear_midi_edits` | Notes heard as they're pressed, drawn, moved and stepped, or not; not said: the other way. | changes | `on`? | 1.42 |
| `solo_midi_items` | The items open in the editor heard alone, or with the song; not said: the other way. | changes | `on`? | 1.42 |
| `set_midi_step` | Step input: a chord played on a MIDI keyboard written at the cursor, a grid cell long, and the cursor after it; not said: the other way. | changes | `on`? | 1.63 |
| `set_midi_staff` | The notes shown written too, on a staff over the roll, and edited there; not said: the other way. | changes | `on`? | 1.63 |
| `edit_midi_inline` | An item edited where it lies in the arrangement, in place of the one that was; none: no item is. | changes | `item`? | 1.43 |
| `set_midi_inline_rows` | The pitches the item edited in the arrangement shows; none: those of its notes. | changes | `rows`? | 1.43 |

## comp_analysis

| action | does | effect | takes | since |
|---|---|---|---|---|
| `rank_takes` | Every take of the group ranked for each stretch (`COMP_CANDIDATES`). | reads | `group`, `stretches` | 1.0 |
| `survey_seams` | Every seam of the comp within `start..end` (none: all), with where each is heard least (`COMP_SEAMS`'s survey; a dry run). | reads | `end`?, `group`, `start`? | 1.0 |
| `propose_best_comp` | The best take for every phrase of `phrase_bars` bars over the stretches (none: the whole song), kept stretches left out, the main take held to: only the phrases whose best take isn't playing (`COMP_BEST`'s plan; a dry run). | reads | `auto`?, `group`, `listen`?, `phrase_bars`?, `stretches`? | 1.0 |
| `trim_seam` | The comp's seam nearest `at` trimmed: the take before ends, and the take after starts, `before_ms` ahead of the first attack there (of either take), with crossfades that long, so the downbeat sounds once (`COMP_SEAM_TRIM`; the double kick at a take switch). | reads | `at`, `before_ms`?, `group` | 1.0 |

## project_history

| action | does | effect | takes | since |
|---|---|---|---|---|
| `begin_history_step` | From now, every step joins one named step until it ends: one undo. | changes | `name`, `timeout_s`? | 1.0 |
| `end_history_step` | End the named step open now. | changes | `name` | 1.0 |
| `mark_history` | Name the point the document is at now, to go back to by name. | changes | `name` | 1.0 |
| `remove_history_mark` | Take a mark's name away; the steps stay. | changes | `name` | 1.0 |
| `restore_history` | Bring the document back to how it was after a step or at a mark, as one new step: nothing of the history is rewritten, and undo takes it back (old `SESSION_HISTORY_RESTORE`). | changes | `to` | 1.0 |

## project_history_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_history` | Every step and mark, newest first, a page at a time (old `SESSION_HISTORY`). | reads | `limit`?, `offset`? | 1.0 |
| `list_changes` | The steps after revision `since`, oldest first, a page at a time (50, 500 at most: old `SESSION_CHANGES`). | reads | `limit`?, `offset`?, `since`? | 1.0 |

## project_file

| action | does | effect | takes | since |
|---|---|---|---|---|
| `new_session` | Make a new song and open it in the background: empty with a form, from a folder (a track a file), or from a REAPER project (refused when its `.session` is there). | changes |  | 1.0 |
| `open_session` | Leave the song open and open another: `name` a version of this song, or `path` any song. | changes | `name`?, `path`? | 1.0 |
| `save_session` | Save the song to its own file, or to `to` and leave its own alone (an untitled song's first save with `to` names it). | changes | `to`? | 1.0 |
| `checkpoint_session` | Save the song and fork a named version from it as it is now (old `SESSION_CHECKPOINT`). | changes | `name` | 1.0 |
| `backup_session` | A consistent copy of the song's file, read back whole: to `to`, else `Backups/` beside it ([`backup_path`]). | changes | `to`? | 1.0 |
| `prune_checkpoints` | Let go of older automatic checkpoints ([`prune_plan`]): keeping the newest `keep`, or none older than `older_than_days`; at least one of the two. | destroys | `dry_run`?, `keep`?, `older_than_days`? | 1.0 |
| `check_saved_session` | Reopen a saved file as a second song and set it beside the one open (old `SESSION_CHECK_SAVED`). | reads | `path` | 1.0 |
| `compare_copy` | What another copy of the song (its folder or its `.session` at `path`), worked on apart, would change here if it were brought in. | reads | `path` | 1.67 |
| `merge_copy` | Bring in what was done in another copy of the song (its folder or its `.session` at `path`) since the two were one, beside what was done here, as one step; the copy stays as it is. | changes | `path`, `seen`? | 1.67 |
| `import_old_session` | Open a song old Studio saved (`from`: its song folder, a file in it, or its Styx folder) as a new session at `to`, built from it as one step and saved there. | changes | `copy_media`?, `from`, `to` | 1.0 |
| `import_show` | Make a new song at `to` of the show recorded in the folder `from`: each input a track, playing the show's own files, with the songs, the sections, the tempo and the markers where they were in the show. | changes | `from`, `to` | 1.56 |
| `open_as_its_own_song` | Leave the song open and open the `.session` at `path` as a song of its own, whichever folder it's in: a copy of it in a new folder beside that one, its media named where it is, never copied. | changes | `path` | 1.0 |
| `choose_light_show` | Play the light show `name` (its file `Ignition/<name>.ignition` in the song's folder) in place of the one the song plays, as one undo step, and save the song naming it. | changes | `name`? | 1.0 |

## project_file_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_versions` | The song's versions, the newest first, and whether it has changes not saved (old `SESSION_VERSIONS`, `SESSION_ALTERNATIVES`). | reads |  | 1.0 |
| `list_recent` | The songs opened lately (old `SESSION_RECENT`). | reads |  | 1.0 |
| `get_opening` | How an open is going (old `SESSION_OPENING`). | reads |  | 1.0 |
| `get_song_file` | The song's title, file and the version open (old `SONG_INFO`'s part that isn't the project's). | reads |  | 1.0 |

## package

| action | does | effect | takes | since |
|---|---|---|---|---|
| `collect` | Copy the song open, or every song of `setlist` that's on this computer, with the recordings they play into a new folder in `to` (or one `.zip` there), and list what they need besides. | changes | `setlist`?, `to`, `zip`? | 1.59 |
| `check_package` | Read the package at `at` (its folder or its `.zip`) file by file against its own list. | reads | `at` | 1.59 |
| `bring_in` | Copy the songs and the set of the package at `at` to this computer's songs and setlists. | changes | `at` | 1.59 |

## jobs

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_jobs` | The jobs going on (old `SESSION_JOBS`). | reads |  | 1.0 |
| `cancel_job` | Ask a job to stop (old `SESSION_JOB_CANCEL`). | changes | `id` | 1.0 |

## render_ahead

| action | does | effect | takes | since |
|---|---|---|---|---|
| `set_render_ahead` | Render ahead or not, how far, and in what blocks; any left out stays. | changes | `block_frames`?, `depth_ms`?, `on`? | 1.0 |

## audio_output

| action | does | effect | takes | since |
|---|---|---|---|---|
| `choose_output` | The device (part of its name, or `system default`: the computer's own output), rate and block size; any left out stays. | changes | `buffer_size`?, `output_device`?, `sample_rate`? | 1.0 |
| `choose_input` | The input device tracks record from (part of its name, or `system default`: the computer's own input). | changes | `input_device` | 1.0 |
| `set_reference_monitor` | The reference monitor: on or off, the output pair by its first output (from 1; 3: outputs 3-4), or back on the master's own (`master`); any left out stays. | changes | `master`?, `on`?, `outputs`? | 1.0 |
| `toggle_monitor` | Toggle one listening control on the monitor output. | changes | `control` | 1.0 |
| `set_monitor` | Set the monitor mode and levels, leaving omitted controls unchanged. | changes | `cut`?, `dim`?, `dim_db`?, `level_db`?, `mode`?, `reference_db`? | 1.0 |
| `play_test_sound` | Play a short tone on the left of the output, then on the right. | changes |  | 1.72 |
| `allow_input` | Have the system ask whether this app may hear an input, where it hasn't yet, and open the input once it may. | changes |  | 1.72 |

## dmx_output

| action | does | effect | takes | since |
|---|---|---|---|---|
| `add_output` | A universe starts going out. | changes | `output` | 1.0 |
| `replace_output` | Change how a universe goes out. | changes | `output` | 1.0 |
| `remove_output` | A universe stops going out (sACN receivers are told it's gone). | changes | `universe` | 1.0 |
| `set_universe_enabled` | Send a universe, or stop sending it while its output is kept. | changes | `enabled`, `universe` | 1.0 |
| `set_enabled` | The desk toggle: nothing goes out while off, and every universe is sent again at once when it comes back on. | changes | `enabled` | 1.0 |
| `set_blind` | Blind (`on`): the room's lights hold the frame going out now and don't change, while the show, the desk, the visualizer and every read of the lights go on with what would go out. | changes | `on` | 1.0 |

## automation_writing

| action | does | effect | takes | since |
|---|---|---|---|---|
| `begin_touch` | A hand takes hold of a parameter: answers the touch. | changes | `address`, `at`? | 1.0 |
| `touch_value` | The hand's value. | changes | `at`?, `touch`, `value` | 1.0 |
| `untouched_value` | A value from a controller with no touch sense: a touch begins on its first and ends a moment after its last. | changes | `address`, `at`?, `value` | 1.0 |
| `end_touch` | The hand lets go. | changes | `at`?, `touch` | 1.0 |
| `punch_preview` | Latch-preview: write what's previewed on a parameter, from `at`. | changes | `address`, `at`? | 1.0 |
| `set_mode_override` | This person's override of every track's mode (REAPER's global override), or none: not saved with the song. | changes | `mode`? | 1.0 |

## reference

| action | does | effect | takes | since |
|---|---|---|---|---|
| `hear_reference` | Hear the reference (`true`) or the mix, from where the song is. | changes | `reference` | 1.0 |
| `swap` | Hear the other one. | changes |  | 1.0 |
| `set_level` | Move the reference by `db`, by hand. | changes | `db` | 1.0 |
| `choose` | Compare with `track`; left out, with the song's own reference tracks. | changes | `track`? | 1.0 |
| `match` | Bring the reference to the mix's loudness: both measured from `from` to `to` seconds (left out, the whole song). | changes | `from`?, `mix_lufs`?, `to`? | 1.0 |

## mastering

| action | does | effect | takes | since |
|---|---|---|---|---|
| `hear_mastering` | Play the song through its mastering section (`true`), turned down to the mix's loudness, or the mix alone (`false`). | changes | `mastering` | 1.86 |
| `swap_mastering` | Hear the other one. | changes |  | 1.86 |

## gain_staging

| action | does | effect | takes | since |
|---|---|---|---|---|
| `match_loudness` | Measure `tracks` over `span` and bring each to `target` on `control`, as one undo step; `dry_run` answers the moves and makes none. | changes |  | 1.0 |

## hand

| action | does | effect | takes | since |
|---|---|---|---|---|
| `go` | The next cue (the first, with none taken), in its list's order; at the end, the first again when the list wraps. | changes |  | 1.0 |
| `back` | The cue before the one taken. | changes |  | 1.0 |
| `go_to` | This cue now. | changes | `cue`, `list` | 1.0 |
| `release` | Let go: the timeline's lights show again. | changes |  | 1.0 |

## dmx_output_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_outputs` | Every universe that goes out, how, and whether output is on ([`DmxOut::outputs`]). | reads |  | 1.0 |
| `output_status` | What each universe last did on the wire ([`DmxOut::status`]). | reads |  | 1.0 |
| `sent_frame` | The bytes `universe` last sent ([`DmxOut::last_sent`]): what's on the wire after parks, encoding and the rate rule, so what a fixture receives. | reads | `count`?, `from`?, `universe` | 1.0 |

## lights_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `frame` | Every patched fixture as the rig got it ([`LightsFrame`]): the fixtures in `universe` only, when one is named (a universe nothing is patched in answers an empty list, not a refusal); with `bytes`, the universes' 512 levels too. | reads | `bytes`?, `universe`? | 1.0 |
| `picture` | The stage from above, `width` by `height` pixels, as a PNG ([`StagePng`]): each fixture a dot where it hangs, in the colour and level it shows; a mover's beam a line the way it points. | reads | `height`, `width` | 1.0 |
| `safety` | What the safety rules hold the lights back from ([`LightsSafety`]): panic, strobes off, and how many fixtures were held in the last frame and ever. | reads |  | 1.0 |

## playback

| action | does | effect | takes | since |
|---|---|---|---|---|
| `select_entry` | `entry` of `column` live (in an exclusive column, alone): the same press twice is the same state. | changes | `column`, `entry` | 1.0 |
| `release_column` | Nothing of `column` live, and its hold let go. | changes | `column` | 1.0 |
| `flash_entry` | A flash entry held (`down`) or let go. | changes | `column`, `down`, `entry` | 1.0 |
| `flash_effect` | Library effect `effect` flashed over `column` (`down`) or let go: a busk one-shot the column has no entry for, played from when it went down, the desk unchanged (no entry added, nothing to save) and the column's owner untouched. | changes | `column`, `down`, `effect` | 1.0 |
| `set_column_param` | One parameter of `column`'s live entries. | changes | `column`, `param`, `value` | 1.0 |
| `lock_column` | Whether a hand's hold of `column` outlasts the next clip. | changes | `column`, `on` | 1.0 |
| `release_all` | Every column but the protected released. | changes |  | 1.0 |
| `hold_over_show` | The desk alone over the programmed show (`on`), or the show seen again under it: what a hold (Walk-in, Blue Out, Black Out) takes. | changes | `on` | 1.0 |
| `set_manual` | The lights by hand alone, off the show (`on`: desync), or synced to it again (`off`: the show crossfaded back in where the playhead is, over [`RESYNC_SECONDS`]). | changes | `on` | 1.0 |
| `recall_look` | Saved look `look` played at `energy` on its fader (0 to 1) and `focus`: every column but the protected released, the recorded cells either side tweened ([`tween`]) and played. | changes | `energy`, `fade`?, `focus`?, `keep`?, `look` | 1.0 |
| `set_masters` | The busk's masters, each that's given ([`Masters`]). | changes | `fx_size`?, `fx_speed`?, `intensity`? | 1.0 |
| `freeze` | The whole stage held as it is now, every fixture's bytes as last sent (strobes closed), its intensity scaled by `level` (0: dark, 1: as it was); pressed again, the same snapshot at the new level. | changes | `level`? | 1.0 |
| `test_fixture` | Fixture `chan` held at `values` (an attribute at its value, as a cue writes it: 0 to 1, pan and tilt in degrees) and `raw` (a channel's offset from its address at a byte, over its attribute's) above the show, until released. | changes | `chan`, `raw`?, `values`? | 1.0 |
| `release_test` | Fixture `chan` given back to the show; none: every fixture under test. | changes | `chan`? | 1.0 |

## show_import

| action | does | effect | takes | since |
|---|---|---|---|---|
| `pair_venue` | The session's copy of a venue (an older import's) dropped for the venue it was copied from, as the open does: answers what was dropped and how the copy differed; nothing when it holds no copy. | changes |  | 1.0 |
| `drum_hits_from_markers` | The song's drum markers (`kick`, `snare 53%`, an older import's) moved to hit items on each drum's track in the Ignition folder, as the open does: answers how many moved, by drum, the tracks and the markers kept; nothing when it has none. | changes |  | 1.0 |

## desk_convert

| action | does | effect | takes | since |
|---|---|---|---|---|
| `convert_show` | Every lighting item's scene, look and effect clips made presses of a desk made for them (a look column per lane's target, an FX column per effect's target), with the FX palettes its entries name, as one undo step; the show plays as it did. | changes |  | 1.0 |
| `desk_from_rig` | A starting desk from the rig: for each group, its level, colour, position, beam, FX and hit columns as its fixtures can use them, filled from the show's palettes and its library's effects (Full, Half and an FX palette per effect made when the show has none), as one undo step. | changes |  | 1.0 |
| `refresh_desk` | The desk given what a starting desk made now has and it doesn't (a scheme's slots added since, their hits; a new group's columns), as one undo step; nothing of its own changed or removed, an entry made by hand kept. | changes |  | 1.0 |

## patch_import

| action | does | effect | takes | since |
|---|---|---|---|---|
| `import_venue` | Pair the session with a venue: its fixtures (with their types), addresses, places, groups, focus points and the role bindings it gives `profile`'s roles are played from the venue, copied into the session never (`show.venue` is set). | changes | `profile`?, `venue` | 1.0 |
| `pairing` | The session's pairing: the venue it's paired with and whether it reads, what a copy it held differed from the venue when it was dropped (opening a session that copied a venue in pairs it), and each name the show uses that the venue lacks (`unmapped`: played as a role or focus role of the name, or nothing). | reads |  | 1.0 |
| `set_venue_focus_point` | Set a focus point in the paired venue (its `palettes.json`), or move the one of that name: metres, x across (stage left +), y downstage (house −), z up. | changes | `name`, `x`, `y`, `z` | 1.0 |
| `remove_venue_focus_point` | Take a focus point out of the paired venue. | changes | `name` | 1.0 |
| `set_venue_beam` | Set a beam preset in the paired venue (its `beams.json`), or change the one of that name: raw attribute values (`[[attribute, level], …]`, each level 0 to 1), these fixtures' own. | changes | `name`, `values` | 1.0 |
| `remove_venue_beam` | Take a beam preset out of the paired venue. | changes | `name` | 1.0 |
| `rig` | The rig as it plays (the paired venue's, else the session's own), compact ([`RigRead`]): each fixture's name, type and mode, DMX addresses, channel layout, place and orientation, and groups; the groups and focus points. | reads |  | 1.0 |

## playback_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `desk_state` | Every column's state ([`Live`]). | reads |  | 1.0 |
| `fixture_tests` | Every fixture under test ([`Tests`]). | reads |  | 1.0 |

## lighting_item_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `unreachable` | The clips of lighting item `item` that no press of the show's desk could play (#1149 step 4): every clip that isn't a press ([`ClipContent::Press`]), every press on a lane that plays no column of the desk or of an entry its column doesn't have. | reads | `item` | 1.0 |
| `drum_hits` | Where the song's drums hit, from the markers the session holds (a marker named for a drum, `kick` or `snare 53%`, is an onset): per section, each onset's kind, strength, seconds, bar and beat in the bar and quarter-note beat; the counts; the onsets in no section and the band's other markers apart. | reads |  | 1.0 |

## mix_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `compare_mixes` | What differs from `a` to `b` (the mix as it stands unless given), in the categories both keep, narrowed by `only`. | reads | `a`, `b`?, `only`? | 1.0 |

## review

| action | does | effect | takes | since |
|---|---|---|---|---|
| `comment` | Leave a comment on the mix at a place, or through a range (`until`), about one `track` or about the whole mix. | changes | `at`, `name`?, `text`, `track`?, `until`? | 1.26 |
| `reply` | Answer a comment: say what you changed. | changes | `done`?, `name`?, `text`, `to` | 1.26 |
| `mark_done` | Tick a comment off, or with `done: false` open it again. | changes | `done`?, `id`, `name`? | 1.26 |
| `rewrite` | Change the words of a comment or reply of your own. | changes | `id`, `name`?, `text` | 1.26 |
| `take_away` | Take a comment or reply of your own away. | destroys | `id`, `name`? | 1.26 |

## review_read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `list_comments` | The comments on the mix still open, in song order. | reads | `brief`?, `done`? | 1.26 |
| `wait_for_comments` | Wait until somebody else says something new about the mix: a comment, a reply, changed words, one opened again. | reads | `name`?, `next`?, `within`? | 1.26 |

## watch

| action | does | effect | takes | since |
|---|---|---|---|---|
| `changes_since` | What was done since revision `since` (an answer's `next`), and by whom. | reads | `since`? | 1.0 |

## preview

| action | does | effect | takes | since |
|---|---|---|---|---|
| `preview_actions` | What these actions would do, run in order as one batch, without doing any of it: whether they'd be applied or which would be refused and why, what each would add, change and remove, and everything that would be destroyed. | reads | `actions`, `if_revision`? | 1.0 |

## read

| action | does | effect | takes | since |
|---|---|---|---|---|
| `get_project` | The whole project, as its description: every track with its strip, every item, the tempo map, marks, sends, effects and envelopes (`project::ProjectState`). | reads |  | 1.0 |
| `get_tracks` | The song's tracks, a line each (`project::TrackLine`): id, name, folder, how many items and from where to where. | reads |  | 1.0 |
| `get_items` | The items heard from `from` to `to` (seconds) on `tracks` (every one when none are named), the earliest first, at most `limit` (100 when none), and how many there are (`project::ItemsBetween`). | reads | `every_lane`?, `from`?, `limit`?, `to`?, `tracks`? | 1.0 |
| `get_score` | A MIDI item's score as it's written, a MusicXML document any notation program opens (`{"name": "…", "musicxml": "…"}`): its voices, spelling, marks and written lengths, for the instrument its track is named for. | reads | `item` | 1.63 |
| `list_steps` | Everyone's steps in the song's shared history, newest first (`project::SharedSteps`), at most `limit` (50 when none). | reads | `limit`?, `offset`? | 1.31 |
| `get_transport` | The transport: playing or not, where, the tempo, the loop, the metronome (`transport::TransportState`). | reads |  | 1.0 |
| `get_session` | Who is here and what each is doing (`session::Session`). | reads |  | 1.0 |
| `list_actions` | Every action there is, with its name, effect and schema. | reads |  | 1.0 |
| `get_rooms` | The organization's rooms (`room::Rooms`), from the rooms store. | reads |  | 1.0 |
| `get_chart` | The song's chart, summed up (`song_chart::ChartSummary`). | reads |  | 1.0 |
| `get_chart_at` | The chart's bar at `at` seconds, or where the transport is (`song_chart::ChartPlace`). | reads | `at`? | 1.0 |
| `get_performance` | The engine's latest load, by track (`performance_meter::PerformanceMeter`). | reads | `limit`?, `sort`? | 1.0 |
| `get_audio_health` | The audio device's health (`performance_meter::AudioHealth`), if it has a reading. | reads |  | 1.0 |
| `get_load` | The session or song opening now, or the last one opened: its stages, the thing in hand, counts, bytes, problems and how far along (`loading::Progress`), or null before anything opened. | reads |  | 1.0 |
| `get_rigs` | The rigs the engine runs (a track's Signal fx holding patches): each one's track, its patches by id and which plays now, as the audio side has it (a patch change that has fired is the playing one). | reads |  | 1.0 |
| `resolve_span` | The span a view is asked to frame, and the tracks named (`timeline::arrangement::resolve_span`). | reads | `ask`, `tracks`? | 1.0 |
| `get_setlists` | Every setlist, event, person and team (`setlist::Setlists`), from the setlist store. | reads |  | 1.0 |
| `get_event_report` | A view of an event: its show order, tech sheet, teams, or one person's schedule, as data and as printable text (`{"report": event_report::Report, "text": "…"}`). | reads | `event`, `report` | 1.0 |
| `get_setlist_changes` | What changed in a setlist from revision `from` (the last published when none) to revision `to` (as it is now when none), as data and as printable text (`{"changes": event_report::Changes, "text": "…"}`). | reads | `from`?, `setlist`, `to`? | 1.0 |
| `get_setlist` | One setlist with each entry's song here or not (`setlist::Resolved`): by its id or its name; with none given the one that's open, or the only one there is. | reads | `setlist`? | 1.0 |
| `get_library` | The song library (`song::Library`), or the songs whose title or artist has `query` in it. | reads | `query`? | 1.0 |
| `get_setlist_problems` | The song and setlist files that couldn't be read, and why (`setlist::FileProblem`s). | reads |  | 1.0 |
| `get_set_performance` | The setlist being played: the current song and the order (`Option<setlist::Performance>`). | reads |  | 1.0 |
| `get_set_prepared` | How ready each song of the set is to be gone to, why one isn't, and the memory they may take (`set_playback::SetPrepared`). | reads |  | 1.44 |
| `get_show_log` | The show log from line `from_line` on (`show_log::ShowLog`): the one being written, or the last. | reads | `from_line`? | 1.56 |
| `get_show_report` | What the show came to, song by song (`show_log::report::ShowReport`). | reads |  | 1.56 |
| `get_show_mode` | Whether show mode is on, and what the last check found (`show_mode::ShowModeNow`). | reads |  | 1.56 |
| `get_show_recording` | What recording the whole show takes, the one going on, and how long the disk lasts (`show_recording::ShowRecordingNow`). | reads |  | 1.56 |
| `get_standby` | Whether this computer stands by for another, how that one is heard, and whether it has the same songs (`standby::Standby`). | reads |  | 1.62 |
| `get_call` | What's called on every screen, and the bars left until it happens (`call::CallNow`). | reads |  | 1.58 |
| `get_clips` | What plays from the clip grid now, and what waits for its beat (`clip_grid::ClipsNow`). | reads |  | 1.74 |
| `get_players_clicks` | The click each player hears, by the outputs only they hear, and how finely it goes (`[player_click::PlayersClick]`). | reads |  | 1.60 |
| `get_needs` | Everything the song open names and doesn't hold, and where each is: its recordings, plug-ins, instruments and models (`Vec<package::Found>`). | reads |  | 1.59 |
| `get_followed_song` | The song the set follows now (`Option<setlist::Followed>`). | reads |  | 1.0 |
| `get_following` | Following an outside clock now (`transport_link::Following`): locked, riding a dropout or lost; where it says; the song note held; the song and place that is. | reads |  | 1.0 |
| `get_account` | Who one is: signed in or out, the organisations (`account::AccountState`), from the app's accounts. | reads |  | 1.0 |
