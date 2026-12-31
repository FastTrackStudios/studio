//! Old Studio's session document and its crop, ported to the project's
//! Loro document: `6985ad98f crates/studio-core/session/session-sync/src/doc/tests.rs`
//! (6 tests) and `src/crop.rs` (5 tests).
//!
//! What changed in the meaning:
//!
//! - Old `SessionDoc` held the engine project as schema 4 (`SessionModel`:
//!   items keyed by guid strings, the project's `ext` sections of string
//!   keys, take markers keyed by `<source path>#<name>`), written from the
//!   engine's read-back with an origin. Now the document is
//!   [`LoroProject`]: every action is the contract's, stored as the
//!   difference it makes; ids are numbers the document owns.
//! - The project's `ext` (string sections an extension kept, `fts.mix`'s
//!   snapshots among them) has no counterpart: mix snapshots are a part of
//!   the project now. What its test protected, one key's write being that
//!   key and not the whole section, is held here by an item kind's own
//!   fields (`data`: one field per fact), the one open set of named values.
//! - A take marker is now a take's own (by item, lane and id), not keyed by
//!   a source path; what the slash test protected, another copy's edit to a
//!   take marker read back as that marker, is ported with a take whose
//!   source path has slashes.
//!
//! - Old `clear_deleted_entities` (a pass clearing the fields an older
//!   build left in deleted records) has no counterpart: the shallow
//!   snapshot leaves deleted records out by itself. Its test is ported as
//!   what it protected.
//!
//! Not built (ignored, each says what): reading old Studio's schema-4 `ext`
//! written whole and
//! crop (a song cut out of a show): nothing in the rewrite cuts a project
//! between two moments.

use crate::LoroProject;
use comping::LaneId;
use item::{Item, ItemAction, ItemId, KindValue, TakeMarker, TakeMarkerId};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackId};

const KICK: TrackId = TrackId(1);

/// The `i`th one-second item on the kick track (from 1), at `i - 1` seconds.
fn item(i: u64) -> Item {
    Item::new(ItemId(i), KICK, "audio", (i - 1) as f64, 1.0)
}

/// A kick track with `n` one-second items on it, one after the other.
fn with_items(n: u64) -> ProjectState {
    ProjectState::from_parts([Track::new(KICK, "Kick")], (1..=n).map(item))
}

fn add(items: impl IntoIterator<Item = Item>) -> Vec<ProjectAction> {
    items.into_iter().map(|item| ItemAction::AddItem { item }.into()).collect()
}

fn copy_of(project: &ProjectState, peer: u64) -> LoroProject {
    let mut copy = LoroProject::new(peer);
    copy.execute_all(&project.building_actions()).expect("the project builds");
    copy
}

fn remove_items(copy: &mut LoroProject, ids: impl IntoIterator<Item = u64>) {
    let actions: Vec<ProjectAction> = ids.into_iter().map(|id| ItemAction::RemoveItem { id: ItemId(id) }.into()).collect();
    copy.execute_all(&actions).expect("the items go");
}

#[test]
fn a_deleted_item_leaves_none_of_its_fields_in_the_snapshot() {
    let mut copy = copy_of(&with_items(2_000), 1);
    let live = copy.shallow_snapshot().len();
    remove_items(&mut copy, 1..=2_000);
    assert_eq!(copy.state(), with_items(0));
    let gone = copy.shallow_snapshot().len();
    // What is left is the fields' tombstones, about half (with the fields
    // kept, nearly all of it).
    assert!(gone * 10 < live * 7, "the deleted items' fields stay: {gone} bytes of {live}");

    // Made again at its key, an item starts from what is written now.
    copy.execute_all(&add([item(1)])).expect("one again");
    assert_eq!(copy.state(), with_items(1));
}

/// Old: 500 items written, 400 then deleted "the old way" (the key only,
/// the record's fields kept); `clear_deleted_entities` clears exactly
/// those 400 (the snapshot shrinks), keeps the 100 live ones, and finds
/// nothing the second time.
///
/// The old internal has no counterpart: every deletion here is the key
/// alone (`write_items`), and the shallow snapshot leaves the deleted
/// records' fields out by itself (the test above), so there's no pass to
/// run once. Ported is what it protected: deleting 400 of 500 shrinks the
/// snapshot, the 100 live ones are kept, and a copy opened from the
/// snapshot has exactly them.
#[test]
fn deleted_items_from_before_are_cleared_once_and_live_ones_are_kept() {
    let mut copy = copy_of(&with_items(500), 1);
    let before = copy.shallow_snapshot().len();
    remove_items(&mut copy, 101..=500);
    let after = copy.shallow_snapshot();
    assert!(after.len() < before, "{} bytes after, {before} before", after.len());
    assert_eq!(copy.state(), with_items(100), "the live ones kept");
    let mut opened = LoroProject::new(2);
    opened.import_all(&[after]).expect("the snapshot opens");
    assert_eq!(opened.state(), with_items(100));
}

/// One item with twenty fields of 50 kB each (old: twenty `fts.mix`
/// snapshots of 50 kB in the project's `ext`): one more field is a small
/// change, not the whole set again.
#[test]
fn one_key_of_the_projects_ext_is_written_as_that_key() {
    let mut big = item(1);
    for i in 0..20 {
        big.data
            .insert(format!("snapshot.{i}"), KindValue::Text(format!("{i}:{}", "x".repeat(50_000))));
    }
    let song = ProjectState::from_parts([Track::new(KICK, "Kick")], [big]);
    let mut copy = copy_of(&song, 1);
    let mut more = song.items.get(ItemId(1)).expect("the item").data.clone();
    more.insert("head".into(), KindValue::Text("snapshot.3".into()));
    let update = copy
        .execute_all(&[ItemAction::SetItemData {
            id: ItemId(1),
            data: more.clone(),
        }
        .into()])
        .expect("one key more");
    assert!(update.len() < 1_000, "one key's write is {} bytes", update.len());
    assert_eq!(copy.state().items.get(ItemId(1)).expect("the item").data, more);
}

/// Old: a document an older build wrote, the project's `ext` as one value
/// (`project.ext = {"fts.mix": {"snapshot.0": "0:xxxxxxxxxx", "snapshot.1":
/// …}}`), is read as it was, and the next write replaces the value with a
/// map of its own (a container), keeping what it read.
#[test]
#[ignore = "not built: reading old Studio's schema-4 document (its `project.ext` sections, written whole by an older build); the project has no `ext`"]
fn a_projects_ext_written_whole_by_an_older_build_is_read_and_replaced() {
    let old = loro::LoroDoc::new();
    let section: std::collections::HashMap<String, loro::LoroValue> = [("snapshot.0", "0:xxxxxxxxxx"), ("snapshot.1", "1:xxxxxxxxxx")]
        .map(|(k, v)| (k.to_owned(), loro::LoroValue::from(v)))
        .into_iter()
        .collect();
    let ext: std::collections::HashMap<String, loro::LoroValue> =
        [("fts.mix".to_owned(), loro::LoroValue::from(section))].into_iter().collect();
    old.get_map("project").insert("ext", ext).expect("the old value");
    old.commit();
    let mut copy = LoroProject::new(9);
    copy.import_all(&[old.export(loro::ExportMode::all_updates()).expect("an export")])
        .expect("imported");
    unimplemented!("the project's ext, read from schema 4: {:?}", copy.state().tracks);
}

/// Old: a take marker keyed `../set in stone/Media/46-Trig.wav#kick.0001`,
/// renamed by another peer, is noted as touched under that key. Now: a
/// take whose source has a path with slashes, its marker moved on one
/// copy, is read back as that marker moved on the other.
#[test]
fn an_edit_to_a_take_marker_whose_key_has_a_slash_is_read_back() {
    let mut take = item(1);
    take.data
        .insert("source".into(), KindValue::Text("../set in stone/Media/46-Trig.wav".into()));
    let song = ProjectState::from_parts([Track::new(KICK, "Kick")], [take]);
    let mut ours = copy_of(&song, 1);
    let marker = TakeMarker {
        length: None,
        id: TakeMarkerId(1),
        at: 0.25,
        name: "kick.0001".into(),
        color: None,
    };
    let added = ours
        .execute_all(&[ItemAction::AddTakeMarker {
            id: ItemId(1),
            lane: LaneId(0),
            marker,
        }
        .into()])
        .expect("a take marker");
    let mut theirs = LoroProject::new(2);
    theirs.import_all(&[ours.snapshot(), added]).expect("the song");
    let moved = theirs
        .execute_all(&[ItemAction::MoveTakeMarker {
            id: ItemId(1),
            lane: LaneId(0),
            marker: TakeMarkerId(1),
            at: 0.5,
        }
        .into()])
        .expect("an edit there");
    ours.import_all(&[moved]).expect("their edit");
    let state = ours.state();
    let item = state.items.get(ItemId(1)).expect("the item");
    let take = item.take(LaneId(0)).expect("the take");
    assert_eq!(
        take.markers.iter().map(|m| (m.id, m.at)).collect::<Vec<_>>(),
        [(TakeMarkerId(1), 0.5)]
    );
    assert_eq!(item.data["source"], KindValue::Text("../set in stone/Media/46-Trig.wav".into()));
    assert_eq!(state, theirs.state());
}

/// A grouped edit and a separate removal, sent through overlapping updates.
#[test]
fn a_replica_reads_the_names_of_the_steps_it_gained() {
    let mut theirs = copy_of(&with_items(1), 1);
    let mut ours = LoroProject::new(2);
    ours.import_all(&[theirs.snapshot()]).expect("imported");
    let since = ours.version();
    assert!(ours.steps_since(&since).unwrap().is_empty());
    theirs.begin_named_group("Place / trim");
    let two = theirs.execute_all(&add([item(2)])).expect("a step");
    let halfway = theirs.version();
    let three = theirs.execute_all(&add([item(3)])).expect("a step");
    theirs.end_group();
    remove_items(&mut theirs, [2, 3]);
    let batch = theirs.missing_from(&since);
    ours.import_all(&[two, three, batch.clone()]).expect("imported");
    let rows = ours.steps_since(&since).unwrap();
    assert_eq!(rows, theirs.steps_since(&since).unwrap());
    assert_eq!(
        rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
        ["Place / trim", "Remove item"]
    );
    assert!(rows.iter().all(|r| r.author == 1 && r.when > 0));
    assert_eq!(ours.steps_since(&halfway).unwrap(), rows[1..]);
    let connected = ours.version();
    ours.import_all(&[batch]).unwrap();
    assert!(ours.steps_since(&connected).unwrap().is_empty());
}

#[test]
fn older_markers_never_display_the_undo_payload() {
    let theirs = LoroProject::new(1);
    let since = theirs.version();
    let map = theirs.doc.get_map("old");
    map.insert("a", 1).unwrap();
    theirs.doc.commit();
    let start = theirs.doc.oplog_vv().get(&1).copied().unwrap();
    map.insert("a", 2).unwrap();
    theirs.doc.set_next_commit_message(&format!("step/42/{start}/[1,2]"));
    theirs.doc.commit();
    let ours = LoroProject::restore(2, &[theirs.snapshot()]).unwrap();
    let rows = ours.steps_since(&since).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "Edit song");
    assert_eq!(rows[0].author, 1);
}

// ── crop: a song cut out of a show ──────────────────────────────────────

/// Old `crop(show, 100, 200)` on items `before` (0–50), `across-start`
/// (90–110, offset 90), `inside` (120–130, offset 120), `across-end`
/// (190–220, offset 190), `after` (300–310): it keeps `across-end` at 90
/// for 10 s, offset 190; `across-start` at 0 for 10 s, offset 100 (10 s
/// cut off its head: it starts 10 s later in the file); `inside` at 20 for
/// 10 s, offset 120. Every item still plays the same audio at the same
/// moment of the song, and names the show's recording (nothing copied).
#[test]
#[ignore = "not built: crop, a song cut out of a show (the project between two moments, moved to start at zero)"]
fn items_inside_move_earlier_and_items_across_an_edge_are_trimmed_there() {
    unimplemented!("crop(project, start, end) -> project");
}

/// Old: an item at 90 for 20 s with a 0.5 s fade in and take volume points
/// at 2 s (0.5) and 15 s (1.0), cropped at 100–200: no fade in, and one
/// volume point, at 5 s, 1.0.
#[test]
#[ignore = "not built: crop, a song cut out of a show (an item's trimmed head drops its fade and moves its take's points)"]
fn a_trimmed_head_moves_the_takes_points_and_drops_the_fade() {
    unimplemented!("crop(project, start, end) -> project");
}

/// Old: markers `verse` at 110 and `outside` at 250, region `chorus`
/// 180–240, tempo 126 from 0 and 92 from 150, cropped at 100–200: `verse`
/// at 10 only; `chorus` 80–100; tempo `[(0, 126), (50, 92)]` (the tempo in
/// force at the cut, then the change).
#[test]
#[ignore = "not built: crop, a song cut out of a show (markers, regions and tempo moved with it)"]
fn markers_regions_and_tempo_follow_the_song() {
    unimplemented!("crop(project, start, end) -> project");
}

/// Old (`Heart isn't Ready`): tempo 160 from 1527 and 107 from 2.3e-13 s
/// past the cut at 1529.5154004250687; cropped from the cut for 200 s, the
/// tempo is `[(0, 107)]`, not 160 with a 107 a picosecond in.
#[test]
#[ignore = "not built: crop, a song cut out of a show (cut at its tempo change, it starts at its own tempo)"]
fn a_song_cut_at_its_tempo_change_starts_at_its_own_tempo() {
    unimplemented!("crop(project, start, end) -> project");
}

/// Old: an envelope `(0, 0), (200, 1), (400, 1)` cropped at 100 for 200 s
/// keeps its level at both edges: `[(0, 0.5), (100, 1), (200, 1)]`.
#[test]
#[ignore = "not built: crop, a song cut out of a show (automation keeps its level at both cut edges)"]
fn automation_keeps_its_level_at_both_edges() {
    unimplemented!("crop of an envelope between two moments");
}
