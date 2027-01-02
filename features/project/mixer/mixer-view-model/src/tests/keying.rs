//! "Key from" on an insert: one step makes the send and the key.

use super::*;
use crate::inserts;
use effect_chains::BlockId;
use effect_keying::{loaded, sources_gone};
use routing::{Channels, Tap};
use signal::{ChainAction, Presets};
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
        matches!(&rows[0], Row::Pick { label, checked: false, edit: Ask::Edit(Edit::Together(actions)) } if label == "Kick" && actions.len() == 3)
    );
    let keyed = picked(&song, comp, "Kick");
    assert_eq!(
        heard(&keyed, comp),
        (vec![(KICK, pair(2), Tap::PreFader)], Some("sidechain:3-4".into()))
    );
    assert_eq!(list(&keyed, comp).expect("still").0, "Key from: Kick");
}

/// Whether effect `id` listens to its key, by every parameter of its own
/// that says so.
fn listening(project: &ProjectState, id: BlockId) -> bool {
    let block = project.effects.block(id.0).expect("there").2;
    let on = block.key_switches().iter().filter(|switch| switch.is_on(block)).count();
    assert!(on == 0 || on == block.key_switches().len(), "all or none: {:?}", block.params);
    on > 0
}

/// Each of ours opens listening to itself: given a key, it's told to
/// listen to it, and let go of it, to itself again.
#[test]
fn an_effect_keyed_is_told_to_listen_and_let_go_listens_to_itself() {
    let tracks = [Track::new(KICK, "Kick"), Track::new(BASS, "Bass")];
    let empty = ProjectState::from_parts(tracks, []);
    for effect in ["fts:comp", "fts:gate", "fts:de-esser", "fts:eq"] {
        let (id, song) = with(&empty, effect);
        let keyed = picked(&song, id, "Kick");
        assert!(!listening(&song, id) && listening(&keyed, id), "{effect}");
        let off = picked(&keyed, id, "Nothing");
        assert_eq!(off.effects.block(id.0).unwrap().2, song.effects.block(id.0).unwrap().2, "{effect}");
    }
}

/// The parameters named here are the effects' own, at these places in their
/// lists, and off to begin with.
#[test]
fn the_switches_are_the_effects_parameters() {
    let ours = [
        ("comp", comp::parameters()),
        ("gate", gate::parameters()),
        ("de-esser", deesser::parameters()),
        ("eq", eq::parameters()),
    ];
    for (effect, parameters) in ours {
        let id = plugin_host::PluginId::parse(&format!("fts:{effect}")).expect("ours");
        let block = Block::new("1", signal::BlockKind::from_processor(&id, effect));
        assert!(!block.key_switches().is_empty());
        for switch in block.key_switches() {
            let own = &parameters[switch.place];
            assert_eq!(
                (&own.id, own.default),
                (&parameters::ParameterId::name(&switch.name), 0.0),
                "{effect}"
            );
        }
    }
}

/// `keyed` as a song from before effects kept names has it: what effect `id`
/// says is under its place in the list.
fn older(keyed: &ProjectState, id: BlockId) -> ProjectState {
    let (owner, layer, block) = keyed.effects.block(id.0).expect("there");
    let places = block.key_switches().into_iter().filter(|switch| switch.is_on(block));
    let old = Block {
        params: places.map(|switch| (switch.place.to_string(), 1.0)).collect(),
        ..block.clone()
    };
    let mut chain = keyed.effects.chain(owner).expect("its chain").clone();
    let there = chain.lanes.iter_mut().find(|each| each.name == layer).expect("its layer");
    there.blocks = vec![old];
    let load = crate::inserts::effects(owner, ChainAction::ReplaceChain { chain });
    keyed.apply(&load).expect("allowed")
}

/// An older song's effect that listens to its key is shown with it, and let
/// go of it, it listens to itself: the number it has doesn't come through.
#[test]
fn an_older_songs_key_is_shown_and_let_go_of() {
    let tracks = [Track::new(KICK, "Kick"), Track::new(SNARE, "Snare"), Track::new(BASS, "Bass")];
    let empty = ProjectState::from_parts(tracks, []);
    for effect in ["fts:comp", "fts:gate", "fts:de-esser", "fts:eq"] {
        let (id, song) = with(&empty, effect);
        let song = older(&picked(&song, id, "Kick"), id);
        assert!(listening(&song, id), "{effect}");
        assert_eq!(list(&song, id).expect("still").0, "Key from: Kick", "{effect}");

        let off = picked(&song, id, "Nothing");
        assert!(!listening(&off, id), "{effect}");
        assert_eq!(
            (heard(&off, id), list(&off, id).expect("still").0),
            ((Vec::new(), None), "Key from".to_owned()),
            "{effect}"
        );

        let again = picked(&off, id, "Snare");
        assert!(listening(&again, id), "{effect}");
        assert_eq!(list(&again, id).expect("still").0, "Key from: Snare", "{effect}");
    }
}

/// A key on 3 and 4 that the compressor never listened to (as "Key from"
/// left it once) isn't shown as its key: picked again, it is.
#[test]
fn a_key_nothing_listens_to_is_picked_again() {
    let (comp, song) = song();
    let mut deaf = picked(&song, comp, "Kick");
    for switch in deaf.effects.block(comp.0).expect("there").2.key_switches() {
        let reset = ChainAction::ResetBlockParameter {
            layer: signal::MAIN.into(),
            block: comp.0.to_string(),
            parameter: switch.name,
        };
        deaf = deaf.apply(&inserts::effects(Owner::Track(BASS), reset)).expect("allowed");
    }
    assert_eq!(list(&deaf, comp).expect("a list").0, "Key from");
    let again = picked(&deaf, comp, "Kick");
    assert!(listening(&again, comp));
    assert_eq!(heard(&again, comp).0, [(KICK, pair(2), Tap::PreFader)], "one send still");
}

/// Copied or moved to another track, it's ducked by the same kick there;
/// where the kick can't reach it, by nothing, not by silence.
#[test]
fn a_keyed_effect_takes_its_key_to_another_track() {
    let (comp, song) = song();
    let keyed = picked(&song, comp, "Kick");
    let onto = |edit: Option<Edit>| done(&keyed, edit.expect("an edit"));
    let sends = |song: &ProjectState, to: TrackId| -> Vec<TrackId> {
        let into = song.routing.sends().iter().filter(|send| send.to_track_id() == Some(to));
        into.map(|send| send.from).collect()
    };
    let copied = onto(inserts::dropped(&keyed, comp, Owner::Track(SNARE), 0, true));
    let copy = BlockId(comp.0 + 1);
    assert_eq!((sends(&copied, SNARE), sends(&copied, BASS)), (vec![KICK], vec![KICK]));
    assert!(listening(&copied, copy) && listening(&copied, comp));
    let moved = onto(inserts::dropped(&keyed, comp, Owner::Track(SNARE), 0, false));
    assert_eq!((sends(&moved, SNARE), sends(&moved, BASS)), (vec![KICK], vec![]));
    assert!(listening(&moved, comp));
    for to in [Owner::Track(KICK), Owner::Master] {
        let alone = onto(inserts::dropped(&keyed, comp, to, 0, true));
        let block = alone.effects.block(copy.0).expect("there").2;
        assert!(!listening(&alone, copy) && block.key.is_none(), "{to:?}");
        assert_eq!(alone.routing.sends().len(), 1, "{to:?}");
    }
}

/// Removed, a keyed effect takes its send with it; made a gate, it's a
/// gate with that key; made a reverb, it has none.
#[test]
fn a_keyed_effect_removed_or_replaced_leaves_no_send_to_nothing() {
    let (comp, song) = song();
    let keyed = picked(&song, comp, "Kick");
    let chosen = |named: &str| {
        fn all(rows: Vec<Row<Ask>>) -> Vec<Row<Ask>> {
            let inside = |row| if let Row::Sub(_, rows) = row { all(rows) } else { vec![row] };
            rows.into_iter().flat_map(inside).collect()
        }
        let rows = all(inserts::menu(&keyed, comp, false, &[], &Presets::default()));
        let edit = rows.into_iter().find_map(|row| match row {
            Row::Pick {
                label,
                edit: Ask::Edit(edit),
                ..
            } if label == named => Some(edit),
            _ => None,
        });
        done(&keyed, edit.unwrap_or_else(|| panic!("{named} is offered")))
    };
    assert!(chosen("Remove").routing.sends().is_empty());
    let gate = chosen("Gate");
    assert!(listening(&gate, comp));
    assert_eq!(list(&gate, comp).expect("a list").0, "Key from: Kick");
    let verb = chosen("Reverb");
    assert!(verb.routing.sends().is_empty() && verb.effects.block(comp.0).unwrap().2.key.is_none());
}

/// The kick deleted, what it alone ducked listens to itself: a gate it
/// opened would have stayed shut.
#[test]
fn a_source_deleted_lets_go_of_what_it_keyed() {
    let (comp, song) = song();
    let (gate, song) = with(&picked(&song, comp, "Kick"), "fts:gate");
    let both = picked(&song, gate, "Snare");
    let after = both.apply_all(&sources_gone(&both, &[KICK])).expect("allowed");
    assert!(!listening(&after, comp) && listening(&after, gate));
    assert_eq!(heard(&after, comp).1, None);
    assert_eq!(sources_gone(&both, &[KICK, SNARE, BASS]), [], "gone with its track");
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
    assert_eq!(sends::out_of(&both, KICK)[0].listeners, ["Compressor"]);
    assert_eq!(sends::out_of(&both, SNARE)[0].listeners, ["Gate"]);
    let one = picked(&both, gate, "Nothing");
    assert_eq!(heard(&one, comp), heard(&song, comp), "the other's as it was");
}

/// A send onto 3 and 4 keys the first effect that takes one with nothing
/// said: keying the second leaves the first what it had.
#[test]
fn an_effect_keyed_without_saying_so_keeps_its_key() {
    let (comp, song) = song();
    let (gate, song) = with(&done(&song, sends::add_aside(&song, KICK, BASS)), "fts:gate");
    assert_eq!(list(&song, comp).expect("a list").0, "Key from", "it listens to itself");
    let (owner, layer, block) = song.effects.block(comp.0).expect("the compressor");
    let listening = ChainAction::EditBlock {
        layer: layer.to_owned(),
        block: block.id.clone(),
        changes: block.key_switches().into_iter().map(|switch| (switch.name, 1.0)).collect(),
        editor: None,
    };
    let song = song.apply(&inserts::effects(owner, listening)).expect("allowed");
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

/// The send itself taken off leaves nothing listening to it, and a copy put
/// beside a keyed effect hears what it does: neither is shut.
#[test]
fn a_keys_send_taken_off_or_its_effect_copied_beside_it_shuts_no_gate() {
    let (id, project) = song();
    let keyed = picked(&project, id, "Kick");
    let send = keyed.routing.sends()[0].id;
    let without = done(&keyed, crate::sends::remove(&keyed, send));
    assert_eq!(heard(&without, id), (Vec::new(), None));
    assert!(!listening(&without, id));

    // Keyed as REAPER's is: a send onto 3 and 4, and no name for it.
    let by_hand = keyed
        .apply(&inserts::effects(
            Owner::Track(BASS),
            ChainAction::SetBlockKey {
                layer: signal::MAIN.into(),
                block: id.0.to_string(),
                key: None,
            },
        ))
        .expect("allowed");
    let copied = done(
        &by_hand,
        inserts::dropped(&by_hand, id, Owner::Track(BASS), 0, true).expect("copies"),
    );
    let keys: Vec<Option<String>> = copied
        .effects
        .chain(Owner::Track(BASS))
        .expect("the chain")
        .lanes
        .iter()
        .flat_map(|layer| layer.blocks.iter().map(|block| block.key.clone()))
        .collect();
    assert_eq!(keys, vec![Some("sidechain:3-4".to_owned()); 2]);
}

/// `song` with a preset loaded over effect `id`: every switch of it `on`,
/// as where it was saved.
fn loading(song: &ProjectState, id: BlockId, on: bool) -> ProjectState {
    let (owner, layer, block) = song.effects.block(id.0).expect("there");
    let saved = Block {
        params: block
            .key_switches()
            .into_iter()
            .filter(|_| on)
            .map(|switch| (switch.name, 1.0))
            .collect(),
        ..block.clone()
    };
    let mut chain = song.effects.chain(owner).expect("its chain").clone();
    let there = chain.lanes.iter_mut().find(|each| each.name == layer).expect("its layer");
    there.blocks = vec![saved];
    let load = crate::inserts::effects(owner, ChainAction::ReplaceChain { chain });
    song.apply_all(&loaded(song, vec![load])).expect("allowed")
}

/// A preset saved from an effect keyed, or from one that wasn't, is loaded
/// onto one that is, or isn't: it listens as its track has it.
#[test]
fn a_preset_loaded_listens_as_its_track_has_it() {
    let tracks = [Track::new(KICK, "Kick"), Track::new(BASS, "Bass")];
    let empty = ProjectState::from_parts(tracks, []);
    for effect in ["fts:comp", "fts:gate", "fts:de-esser", "fts:eq"] {
        let (id, song) = with(&empty, effect);
        let keyed = picked(&song, id, "Kick");
        for saved_keyed in [true, false] {
            let alone = loading(&song, id, saved_keyed);
            assert!(!listening(&alone, id), "{effect}: nothing feeds it here");
            let still = loading(&keyed, id, saved_keyed);
            assert!(listening(&still, id), "{effect}: the kick keys it still");
            assert_eq!(heard(&still, id), heard(&keyed, id), "{effect}");
        }
    }
}

#[test]
fn source_picker_flattens_folders_and_pages() {
    let tracks = (1..=48).map(|n| Track {
        parent: (n > 3).then_some(KICK),
        ..Track::new(TrackId(n), format!("Input {n}"))
    });
    let (id, project) = with(&ProjectState::from_parts(tracks, []), "fts:comp");
    let (title, choices) = inserts::key_choices(&project, id.0).unwrap();
    assert_eq!(crate::key_title(&project, id.0), Some(title));
    assert_eq!(choices.len(), 47);
    assert!(choices.iter().all(|row| matches!(row, Row::Pick { .. })));
}

#[test]
fn recalling_a_key_replaces_the_new_source_instead_of_mixing_them() {
    use mix_snapshot::{SnapshotAction, SnapshotId};

    let (comp, initial) = song();
    let kick = picked(&initial, comp, "Kick");
    let id = SnapshotId(1);
    let kept = kick
        .apply(
            &SnapshotAction::TakeSnapshot {
                id,
                name: "Kick keys bass".into(),
                scope: None,
                only: None,
                parent: None,
            }
            .into(),
        )
        .unwrap();
    let snare = picked(&kept, comp, "Snare");
    assert_eq!(heard(&snare, comp).0, [(SNARE, pair(2), Tap::PreFader)]);
    let back = snare
        .apply(
            &SnapshotAction::RecallSnapshot {
                id,
                scope: None,
                only: None,
            }
            .into(),
        )
        .unwrap();
    assert_eq!(heard(&back, comp), heard(&kick, comp));
    assert!(listening(&back, comp));
}

#[test]
fn a_sidechain_without_a_listener_keeps_the_channel_label() {
    let (_, song) = song();
    let wired = done(&song, sends::add_aside(&song, KICK, BASS));
    let row = sends::out_of(&wired, KICK).remove(0);
    assert_eq!(row.onto, Some(pair(2)));
    assert!(row.listeners.is_empty());
    assert!(matches!(&sends::send_rows(&wired,&row)[0],Row::Heading(name) if name=="Channels 3/4"));
}
