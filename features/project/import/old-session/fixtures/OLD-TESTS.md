# The old format's own tests

Every test old Studio (`6985ad98f`) had of its song format, and what stands
for it now. `old-session` only reads: it never writes an old file, so a test
of the old writer has nothing left to run against. The four layouts and
schemas 1 to 4 it reads were each written by the old writers themselves
([README](README.md)), so the bytes are theirs, not a copy of our reader's
idea of them.

"Now" names today's tests: `old-session`'s in
[`../src/tests`](../src/tests), the others in the crate named.

## Covered by the reader

| Old test | Now |
|---|---|
| `store`: `the_song_loads_back_compacted_or_not` | `the_store_reads_as_the_song_it_was_written_from`, for the compacted store and the one that isn't |
| `store`: `another_schema_is_refused` | Not refused any more: schemas 1 to 3 open and say so, `every_schema_opens_as_a_project_and_says_which_it_was` |
| `store`: `a_blob_is_kept_once`; `project`: `a_manifest_referencing_a_missing_object_fails_loudly` | A state that isn't there is said and the song opens: `nothing_the_project_cant_hold_is_dropped_without_a_word` (`state_missing`) |
| `parts`: `a_file_from_before_parts_reads_with_none`; `convert`: `a_store_alone_gets_an_id_and_a_session_from_its_timing` | `the_session_document_is_there_in_each_layout_that_has_one` |
| `parts`: `the_closed_file_alone_opens_anywhere`; `convert`: `the_one_file_opens_from_wherever_it_is_copied` | `media_paths_are_written_from_the_new_session_folder`: opened from one folder for a song in another |
| `convert`: `a_folder_is_read_by_its_headers_not_its_names`; `file`: `a_files_header_says_what_it_is`; `project`: `a_directory_without_a_manifest_is_not_a_project` | `each_layout_is_found_from_its_folder_and_its_files`, `a_new_session_folder_is_not_an_old_one` |
| `convert`: `the_pair_becomes_one_file_with_everything_in_it`; `file`: `an_engines_bare_snapshot_opens_as_a_session_file` | The `pair` and `pair-snapshot` layouts, in every test that goes over `MODEL_FORMATS` |
| `doc`: `a_session_round_trips_through_its_document`; `file`: `a_session_file_keeps_what_was_saved` | `the_store_reads_as_the_song_it_was_written_from` |
| `fixed_lanes`: `lanes_and_comps_survive_the_build_path` | `items_takes_lanes_and_comps_carry` |
| `composite_envelope`: `the_daw_format_keeps_all_five`; `project`: `a_saved_project_reloads_with_the_same_entities` | `automation_carries_onto_its_targets`, `tracks_folders_and_the_mixer_carry`, `tempo_markers_and_regions_carry` |
| `project`: `a_project_opens_from_its_parts_as_from_its_directory`; `oplog`: `a_hand_edited_daw_loads_with_its_oplog_discarded`, `a_hand_edited_manifest_discards_history_on_load` | `a_styx_folder_opens_as_the_reaper_project_it_was_made_from`, `an_edited_styx_folder_says_its_edits_are_not_carried` |
| `store`: `an_alternative_still_opens_after_its_song_is_folded_shallow`, `an_alternative_is_the_song_forked_and_edited_on_its_own` | The song opens and its alternatives are named: `nothing_the_project_cant_hold_is_dropped_without_a_word` (`branches`) |

## Another format's now

| Old tests | Now |
|---|---|
| `rpp_roundtrip` (14), `session_roundtrip` (15), the REAPER half of `fixed_lanes` and `composite_envelope` | They wrote the old document to a REAPER project. Today's session is written by `project-to-rpp` and read by `rpp-to-project`, with round-trip tests of their own; an old session gets there through this import |
| `session/time` (5), `session/clock`, `follow` (5), `lead` (3) | The timeline and following a leader: `tempo-map`, `transport-link` |
| `session/host`, `service`, `extension`, `extensions` (15) | Extensions with a namespace each. The song's own key-value store is `script-state`; who may do what is `session` |
| `song-file/new` (4) | Making a song: `project-file`, `session-history` |

## Not applicable: the old writer's own upkeep

Each is about how old Studio wrote, folded or merged its file. Nothing
writes that file any more, and the import opens it read-only
(`the_old_folder_is_left_as_it_was`).

- `compact`, all 10: collecting objects nothing points at.
- `oplog`, the other 10: storing, merging and trimming the log.
- `parts`: `the_song_keeps_one_id`, `a_part_round_trips_through_updates_and_compaction`,
  `a_peer_is_answered_with_what_it_lacks`, `an_arrangement_is_a_branch_with_its_own_session`,
  `the_parts_are_what_a_session_file_writes_through`, `the_id_reads_from_the_files_first_pages`.
- `store`: `a_checkpoint_shares_the_song_and_outlives_its_compaction`,
  `a_noted_step_outlives_compaction_and_opens_as_it_was`, `a_checkpointed_project_is_one_file`,
  `a_fold_written_after_a_later_one_changes_nothing`,
  `a_shallow_song_keeps_its_session_and_its_archive_the_rest`, `archiving_again_adds_only_what_is_new`.
- `project`: `a_project_directory_holds_exactly_two_entries`,
  `a_project_saved_under_the_old_extension_still_opens_and_is_renamed`,
  `saving_clears_the_modified_flag_and_editing_sets_it`.
- `convert`: `a_conversion_stopped_before_the_trash_finishes_on_the_next_run`. The import
  makes a new folder and moves nothing to the trash.
- `session/doc`, the other 8, `session/changes` (3) and `session/file`: `a_session_kept_in_another_file`,
  `every_edit_is_kept_without_a_save`, `a_missing_file_is_refused_not_made`: two people
  editing the old document at once, and its undo. Today's document has its own in `loro-project`
  and `session-history`.
- `template`, all 8: `.dawtemplate` was a library only. Nothing in old Studio outside
  that module and these tests ever read or wrote one, so no such file exists. Track
  templates today are `timeline-view-model`'s `templates`.
