//! "Key from" on an insert: one step makes the send and the key.

use super::*;
use crate::inserts;
use effect_chains::BlockId;
use signal::Presets;
use track::Track;

const KICK: TrackId = TrackId(1);
const SNARE: TrackId = TrackId(2);
const BASS: TrackId = TrackId(3);

fn done(project: &ProjectState, edit: Edit) -> ProjectState {
    match edit {
        Edit::Project(action) => project.apply(&action).expect("allowed"),
        Edit::Together(actions) => project.apply_all(&actions).expect("allowed"),
        other => panic!("not the project's: {other:?}"),
    }
}

fn with(project: &ProjectState, processor: &str) -> (BlockId, ProjectState) {
    let (id, edit) = inserts::add(project, Owner::Track(BASS), processor).expect("an effect");
    (id, done(project, edit))
}

/// A kick, a snare, and a bass through a compressor.
fn song() -> (BlockId, ProjectState) {
    let tracks = [Track::new(KICK, "Kick"), Track::new(SNARE, "Snare"), Track::new(BASS, "Bass")];
    with(&ProjectState::from_parts(tracks, []), "fts:comp")
}

/// The insert's "Key from" list: what it's called, and its rows.
fn list(project: &ProjectState, id: BlockId) -> Option<(String, Vec<Row<Ask>>)> {
    let rows = inserts::menu(project, id, false, &[], &Presets::default());
    rows.into_iter().find_map(|row| match row {
        Row::Sub(label, rows) if label.starts_with("Key from") => Some((label, rows)),
        _ => None,
    })
}

fn picked(project: &ProjectState, id: BlockId, name: &str) -> ProjectState {
    let (_, rows) = list(project, id).expect("takes a key");
    let edit = rows.into_iter().find_map(|row| match row {
        Row::Pick {
            label,
            edit: Ask::Edit(edit),
            ..
        } if label == name => Some(edit),
        _ => None,
    });
    done(project, edit.unwrap_or_else(|| panic!("{name} is offered")))
}

/// What the bass receives aside, and the key its effect `id` has.
fn heard(project: &ProjectState, id: BlockId) -> (Vec<(TrackId, Channels, Tap)>, Option<String>) {
    let sends = project.routing.sends().iter().filter_map(|send| match send.to {
        Destination::Track { track: BASS, channels } => Some((send.from, channels, send.tap)),
        _ => None,
    });
    (sends.collect(), project.effects.block(id.0).expect("there").2.key.clone())
}

const fn pair(start: u32) -> Channels {
    Channels { start, count: 2 }
}

#[test]
fn key_from_makes_one_undo_step() {
    let (comp, song) = song();
    let (label, rows) = list(&song, comp).expect("a compressor takes a key");
    assert_eq!(label, "Key from");
    assert!(
        matches!(&rows[0], Row::Pick { label, checked: false, edit: Ask::Edit(Edit::Together(actions)) } if label == "Kick" && actions.len() == 2)
    );
    let keyed = picked(&song, comp, "Kick");
    assert_eq!(
        heard(&keyed, comp),
        (vec![(KICK, pair(2), Tap::PreFader)], Some("sidechain:3-4".into()))
    );
    assert_eq!(list(&keyed, comp).expect("still").0, "Key from: Kick");
}

#[test]
fn another_source_takes_the_firsts_place_and_nothing_takes_it_off() {
    let (comp, song) = song();
    let snare = picked(&picked(&song, comp, "Kick"), comp, "Snare");
    assert_eq!(heard(&snare, comp).0, [(SNARE, pair(2), Tap::PreFader)]);
    for off in ["Nothing", "Snare"] {
        assert_eq!(heard(&picked(&snare, comp, off), comp), (vec![], None), "{off}");
    }
}

#[test]
fn two_effects_on_a_track_are_keyed_apart() {
    let (comp, song) = song();
    let (gate, song) = with(&picked(&song, comp, "Kick"), "fts:gate");
    let both = picked(&song, gate, "Snare");
    assert_eq!(list(&both, comp).expect("a list").0, "Key from: Kick");
    assert_eq!(list(&both, gate).expect("a list").0, "Key from: Snare");
    assert_eq!(heard(&both, gate).1.as_deref(), Some("sidechain:5-6"));
    let one = picked(&both, gate, "Nothing");
    assert_eq!(heard(&one, comp), heard(&song, comp), "the other's as it was");
}

/// A send onto 3 and 4 keys the first effect that takes one with nothing
/// said: keying the second leaves the first what it had.
#[test]
fn an_effect_keyed_without_saying_so_keeps_its_key() {
    let (comp, song) = song();
    let (gate, song) = with(&done(&song, sends::add_aside(&song, KICK, BASS)), "fts:gate");
    assert_eq!(list(&song, comp).expect("a list").0, "Key from: Kick");
    let both = picked(&song, gate, "Snare");
    assert_eq!(heard(&both, comp).1.as_deref(), Some("sidechain:3-4"));
    assert_eq!(list(&both, comp).expect("a list").0, "Key from: Kick");
    assert_eq!(list(&both, gate).expect("a list").0, "Key from: Snare");
}

#[test]
fn a_source_that_would_feed_back_is_dim_and_a_reverb_takes_no_key() {
    let (comp, song) = song();
    let (verb, song) = with(&done(&song, sends::add(&song, BASS, SNARE)), "fts:reverb");
    let (_, rows) = list(&song, comp).expect("a list");
    assert!(
        rows.iter().any(|row| matches!(row, Row::Dim(why) if why.starts_with("Snare"))),
        "{rows:?}"
    );
    assert!(list(&song, verb).is_none());
}
