//! Old Studio's alignment and drift between an engine's song and the
//! document's, ported to the rewrite's diff between two projects
//! ([`session_text::changes`]): `6985ad98f
//! crates/studio-core/session/session-sync/src/align/tests.rs` (4 tests) and
//! `src/drift.rs` (4 tests).
//!
//! What changed in the meaning:
//!
//! - **Align.** Old engines minted their own guid for every FX and MIDI
//!   item, so the same song read back from an engine named them under ids
//!   the document didn't know, and a diff would remove and add each one
//!   again; `renames` paired them up first. In the rewrite the ids are the
//!   document's (`SlotId`, `ItemId`) and an engine plays the document as it
//!   is, so there's nothing to rename. What the tests protected is that the
//!   same song read from elsewhere makes nothing again, and that what really
//!   differs is still changed: ported through the one place a song comes
//!   back from outside, the session text (written, read back, and imported
//!   as `changes`). The old song's automated parameter (an envelope naming
//!   its FX, `fx:<guid>:3`, renamed with it) has no counterpart: an
//!   envelope names its effect by the document's id, which never changes.
//! - **Drift.** Old `drift(engine, doc)` named where the engine's read-back
//!   differed from the document (part, track, FX, field) from the steps
//!   `diff` would take; `digest` fingerprinted each part so a check cost
//!   nothing when they agreed; the bridge ran it after every apply. The
//!   naming is `changes` now: the contract's own edits, named by action
//!   (`set_volume` on a strip, `bypass_block` on an effect: the effects
//!   are signal-chain blocks now). The
//!   digest is [`digest`]: a fingerprint of each track and of the song's
//!   own things, so two songs are told apart part by part. An engine
//!   checked against its document after every apply has no counterpart: it
//!   plays the document itself.

use crate::{Part, changes, digest, from_text, to_text};
use effect_chains::old::{EffectId, FxAction, Slot};
use effect_chains::{BlockId as SlotId, Owner as Chain};
use item::{Item, ItemAction, ItemId};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

const KEYS: TrackId = TrackId(1);

fn build(actions: Vec<ProjectAction>) -> ProjectState {
    ProjectState::default().apply_all(&actions).expect("the song builds")
}

fn track(id: TrackId, name: &str) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(id, name),
    }
    .into()
}

fn fx(track: TrackId, slot: u64, effect: &str, name: &str) -> ProjectAction {
    FxAction::AddEffect {
        chain: Chain::Track(track),
        slot: Slot::new(SlotId(slot), EffectId::new(effect), name),
        at: None,
    }
    .into()
}

fn midi(id: u64, at: f64) -> ProjectAction {
    ItemAction::AddItem {
        item: Item::new(ItemId(id), KEYS, "midi", at, 2.0),
    }
    .into()
}

/// Old `song(ids)`: a Keys track with ReaEQ and ReaComp, and two MIDI
/// items, a verse at 0 and a chorus at 8.
fn song() -> ProjectState {
    build(vec![
        track(KEYS, "Keys"),
        fx(KEYS, 1, "vst:ReaEQ", "ReaEQ"),
        fx(KEYS, 2, "vst:ReaComp", "ReaComp"),
        midi(10, 0.0),
        midi(11, 8.0),
    ])
}

/// The song as it comes back from outside: written out and read in again.
fn read_back(project: &ProjectState) -> ProjectState {
    from_text(&to_text(project)).expect("the text reads back")
}

/// Each action as its JSON, for naming what it is and what it's on.
fn named(actions: &[ProjectAction]) -> Vec<serde_json::Value> {
    actions
        .iter()
        .map(|action| serde_json::to_value(action).expect("an action serializes"))
        .collect()
}

fn mentions(actions: &[serde_json::Value], what: &str, key: &str, id: u64) -> bool {
    actions.iter().any(|action| action["action"] == what && action[key] == id)
}

// ── align ───────────────────────────────────────────────────────────────

#[test]
fn the_same_song_under_an_engines_own_ids_is_only_renamed() {
    let doc = song();
    let engine = read_back(&doc);
    assert_eq!(engine, doc, "the same song, under the same ids");
    assert!(changes(&engine, &doc).is_empty(), "nothing is made again");
}

#[test]
fn what_really_differs_is_never_renamed() {
    let engine = song();
    // Another plugin in the second slot; the chorus moved.
    let doc = engine
        .apply_all(&[
            FxAction::ReplaceEffect {
                id: SlotId(2),
                effect: EffectId::new("vst:ReaXcomp"),
                name: "ReaXcomp".into(),
                state: None,
            }
            .into(),
            ItemAction::MoveItem {
                id: ItemId(11),
                track: KEYS,
                position: 9.0,
            }
            .into(),
        ])
        .expect("the edits");
    let found = changes(&engine, &doc);
    let names = named(&found);
    assert_eq!(engine.apply_all(&found).expect("the changes run"), doc, "{names:#?}");
    let text = serde_json::to_string(&names).expect("json");
    assert!(text.contains("ReaXcomp"), "the second slot's plugin changes: {names:#?}");
    assert!(mentions(&names, "move_item", "id", 11), "the chorus moves: {names:#?}");
    assert!(
        !names
            .iter()
            .any(|action| action["block"] == "1" || action["id"] == 1 || action["id"] == 10),
        "the EQ (slot 1) and the verse (item 10) are left alone: {names:#?}"
    );
}

#[test]
fn a_model_already_under_the_docs_ids_has_nothing_to_rename() {
    let doc = song();
    assert!(changes(&doc, &doc).is_empty());
}

#[test]
fn two_equal_items_in_one_place_pair_once_each() {
    let doc = build(vec![track(KEYS, "Keys"), midi(1, 0.0), midi(2, 0.0)]);
    let engine = read_back(&doc);
    assert_eq!(engine.items.all().len(), 2, "two items in one place stay two");
    assert_eq!(engine, doc);
    assert!(changes(&engine, &doc).is_empty());
}

// ── drift ───────────────────────────────────────────────────────────────

const KICK: TrackId = TrackId(1);
const SNARE: TrackId = TrackId(2);

/// Old drift `song()`: Kick and Snare at volume 1, each with an EQ.
fn kit() -> ProjectState {
    build(vec![
        track(KICK, "Kick"),
        track(SNARE, "Snare"),
        fx(KICK, 1, "vst:ReaEQ", "EQ"),
        fx(SNARE, 2, "vst:ReaEQ", "EQ"),
    ])
}

/// A track only one of them has, and what is no track's, are parts too.
#[test]
fn a_stray_track_and_the_songs_own_things_are_parts_that_differ() {
    let doc = kit();
    let engine = doc
        .apply_all(&[
            track(TrackId(3), "Stray"),
            tempo_map::TempoAction::SetTempoAt { at: 0.0, bpm: 98.0 }.into(),
        ])
        .expect("the engine's drift");
    assert_eq!(digest(&engine).differing(&digest(&doc)), [Part::Track(TrackId(3)), Part::Song]);
}

/// Old: the same song (only the chart differs, which is the document's,
/// not the engine's) has the same digest and no drift.
#[test]
fn the_same_song_has_the_same_digest_and_no_drift() {
    let (engine, doc) = (kit(), kit());
    assert!(changes(&engine, &doc).is_empty(), "no drift");
    assert_eq!(digest(&engine), digest(&doc));
    assert!(digest(&engine).differing(&digest(&doc)).is_empty());
}

#[test]
fn a_track_and_an_fx_that_differ_are_named() {
    let doc = kit();
    let engine = doc
        .apply_all(&[
            MixerAction::SetVolume {
                id: KICK.into(),
                gain: 0.5,
            }
            .into(),
            FxAction::SetEffectEnabled {
                id: SlotId(2),
                enabled: false,
            }
            .into(),
            FxAction::SetParameter {
                id: SlotId(2),
                index: 3,
                value: 0.25,
            }
            .into(),
        ])
        .expect("the engine's drift");
    let names = named(&changes(&engine, &doc));
    assert!(mentions(&names, "set_volume", "id", KICK.0), "Kick's volume: {names:#?}");
    let on_eq: Vec<&str> = names
        .iter()
        .filter(|action| action["block"] == "2" && action["owner"]["track"] == SNARE.0)
        .filter_map(|action| action["action"].as_str())
        .collect();
    // Old: `["fx.enabled", "fx.params"]`. The effects are signal-chain
    // blocks now, so the names are the chain's.
    assert_eq!(on_eq, ["bypass_block", "reset_block_parameter"], "the Snare's EQ: {names:#?}");
    assert_eq!(
        digest(&engine).differing(&digest(&doc)),
        [Part::Track(KICK), Part::Track(SNARE)],
        "both tracks' fingerprints, and nothing else's"
    );
}

#[test]
fn what_only_one_side_has_is_missing_or_extra() {
    let doc = kit();
    let engine = doc
        .apply_all(&[FxAction::RemoveEffect { id: SlotId(2) }.into(), track(TrackId(3), "Stray")])
        .expect("the engine's drift");
    let found = changes(&engine, &doc);
    let names = named(&found);
    assert_eq!(engine.apply_all(&found).expect("the changes run"), doc);
    assert!(
        names.iter().any(|action| action["action"] == "remove_track" && action["id"] == 3),
        "the Stray is extra: {names:#?}"
    );
    assert!(
        names.iter().any(|action| action["action"] == "add_block"
            && action["owner"]["track"] == SNARE.0
            && action["block"]["kind"]["plugin"]["id"] == "ReaEQ"),
        "the Snare's EQ is missing: {names:#?}"
    );
}

/// Old: `snake("VisibleInTcp") == "visible_in_tcp"`, `snake("Volume") ==
/// "volume"`: what differs was named in snake case. The names are the
/// actions' own now, in snake case as every action is.
#[test]
fn snake_names() {
    let names = named(&[
        MixerAction::SetVolume {
            id: KICK.into(),
            gain: 0.5,
        }
        .into(),
        TrackAction::RenameTrack {
            id: KICK,
            name: "Kick In".into(),
        }
        .into(),
        FxAction::SetEffectEnabled {
            id: SlotId(1),
            enabled: false,
        }
        .into(),
    ]);
    let names: Vec<&str> = names.iter().filter_map(|action| action["action"].as_str()).collect();
    assert_eq!(names, ["set_volume", "rename_track", "set_effect_enabled"]);
}
