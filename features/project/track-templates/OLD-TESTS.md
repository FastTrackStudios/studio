# The old template's own tests

What old Studio (`6985ad98f`) tested of its matcher (`monarchy`), its
template (`dynamic-template`) and the scenes over it, and what stands for
each now.

## The matcher

| Old test | Now |
|---|---|
| `utils`: `test_contains_word_*` (7) | The same seven, by their old names, in [`track-template/src/words.rs`](track-template/src/words.rs) |
| `visitor`: `removes_empty_children`, `keeps_nodes_with_children` | A folder is made only when something lands in it: `organize_puts_each_track_where_its_name_lands` |
| `visitor`: `promotes_single_child_content`, `does_not_promote_when_parent_has_items`, `does_not_promote_when_multiple_children` | `one_fills_several_share_a_folder_none_is_unsorted`, `only_a_second_kit_needs_the_acoustic_wrapper`. Corrected: a lone track keeps its family's folder, which feeds its bus (`a_lone_track_still_goes_in_its_group_folder`) |
| `visitor`: `collects_items_when_node_has_children`, `does_not_collect_when_no_children` | `one_fills_several_share_a_folder_none_is_unsorted`. Corrected: what nothing matches goes in `UNSORTED` even when nothing else matched |
| `visitor`: `removes_file_extension`, `removes_track_number_prefix`, `strips_context_from_parent`, `numbers_duplicate_names`, `preserves_meaningful_word_when_only_numbers_remain`, `prefixes_numbers_with_parent_name` | Not applicable: they shortened the names of a printed list. Filing moves a track and leaves the name a person gave it |
| `structure` (29): `map_names_*`, `map_items_*`, `for_each_node_*`, `flatten_items_*`, `walk_*`, `retain_children_*`, `sort_children_by_*`, `node_count_*` | Not applicable: walks of a tree type of its own. Filing now makes the project's own tracks, whose order and folders `track` tests |

## The multitrack examples

The four recordings' file names, their songs and people renamed, are in
[`golden-template/src/tests/multitracks.rs`](golden-template/src/tests/multitracks.rs),
each file with the folder it's filed in and, where that changed, the old one.

## Scenes, visibility, layouts and icons

| Old | Now |
|---|---|
| `scenes`, `visibility`: show one family's tracks, folded as the task needs | Track views: Overview, Drums, Bass, Guitars, Keys and Vocals from the song's own folders, and any a person saves. A view changes one window and never the song. `a_prepared_song_has_a_view_per_family_and_its_icons`, `track_views_recall_only_the_window_and_keep_new_tracks`; the phone's picker, `track_views_phone_tools_fit_and_recall_without_a_project_edit` |
| `layouts`: a theme's name for how a strip is drawn (small for the guide and the reference) | The mixer's Layout menu, kept with each screenset: strip width, inserts, channel controls, pinned buses, a saved view. `mixer_layout_pins_a_bus_outside_the_bank` |
| `icons` | Set by filing and by preparing, on 111 of the template's groups: `its_counts_are_old_studios`, `a_prepared_song_has_a_view_per_family_and_its_icons` |

The other scenes were sizes for one task (comping, editing, effects) and
are what a saved view and the window's zoom already keep; their golden
pictures were of old Studio's own window.
