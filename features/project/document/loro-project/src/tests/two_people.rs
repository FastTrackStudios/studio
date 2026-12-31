//! Two people making something at the same moment: both take the next free
//! number, and both keep what they made (`rescue`). Each test edits copies
//! that haven't heard of each other, lets them meet, and reads every copy.

use automation::{AutomationAction, Envelope, EnvelopeId, Target};
use effect_chains::{EffectsAction, Owner};
use item::{Item, ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use mixer::MixerAction;
use project::{HistoryAction, ProjectAction, ProjectState};
use routing::{RoutingAction, Send, SendId};
use track::{Track, TrackAction, TrackId};

use crate::LoroProject;

pub(super) fn track(id: u64, name: &str) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(TrackId(id), name),
    }
    .into()
}

/// An item on `track`, told apart by where it starts.
pub(super) fn item(id: u64, track: u64, at: f64) -> ProjectAction {
    ItemAction::AddItem {
        item: Item::new(ItemId(id), TrackId(track), "audio", at, 1.0),
    }
    .into()
}

fn effect(id: u64, owner: Owner, kind: &str) -> ProjectAction {
    EffectsAction {
        owner,
        action: signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: signal::Block::new(id.to_string(), signal::BlockKind::Signal(kind.into())),
            at: None,
        },
    }
    .into()
}

/// Copies of the one song `song` makes, each its own peer.
pub(super) fn copies<const N: usize>(song: &[ProjectAction]) -> [LoroProject; N] {
    let mut made = LoroProject::new(100);
    made.execute_all(song).expect("the song builds");
    let whole = made.snapshot();
    std::array::from_fn(|n| {
        let mut copy = LoroProject::new(n as u64 + 1);
        copy.import_all(std::slice::from_ref(&whole)).expect("the song opens");
        copy
    })
}

pub(super) fn run(copy: &mut LoroProject, actions: &[ProjectAction]) {
    copy.execute_all(actions).expect("the edit is taken");
}

/// What `to` lacks of `from`, or none.
pub(super) fn owed(from: &LoroProject, to: &LoroProject) -> Option<Vec<u8>> {
    from.updates_since(&to.version()).expect("a version")
}

/// Everybody sends everybody what they lack until nobody lacks anything;
/// the project every copy then reads.
pub(super) fn meet(copies: &mut [LoroProject]) -> ProjectState {
    for _ in 0..20 {
        let mut quiet = true;
        for from in 0..copies.len() {
            for to in 0..copies.len() {
                let Some(update) = owed(&copies[from], &copies[to]) else { continue };
                quiet = false;
                copies[to].receive(&[update]).expect("changes");
            }
        }
        if quiet {
            let state = copies[0].state();
            for copy in copies.iter() {
                assert_eq!(copy.state(), state, "every copy reads the same project");
                let mut whole = LoroProject::new(99);
                whole.import_all(&[copy.snapshot()]).expect("a snapshot");
                assert_eq!(whole.state(), state, "and so does one that opens it now");
            }
            return state;
        }
    }
    panic!("the copies never agreed");
}

/// The tracks' names, sorted: which number each has is no promise.
pub(super) fn names(state: &ProjectState) -> Vec<&str> {
    let mut names: Vec<&str> = state.tracks.all().iter().map(|track| track.name.as_str()).collect();
    names.sort_unstable();
    names
}

pub(super) fn named(state: &ProjectState, name: &str) -> TrackId {
    let named: Vec<TrackId> = state
        .tracks
        .all()
        .iter()
        .filter(|track| track.name == name)
        .map(|track| track.id)
        .collect();
    let [id] = named.as_slice() else {
        panic!("one track called {name}, not {named:?}")
    };
    *id
}

/// Where the items on `track` start.
fn starts(state: &ProjectState, track: TrackId) -> Vec<f64> {
    let mut starts: Vec<f64> = state.items.on(track).map(|item| item.position).collect();
    starts.sort_by(f64::total_cmp);
    starts
}

#[test]
fn two_tracks_added_at_once_are_both_there() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    let level = |id: u64, gain: f64| -> ProjectAction {
        MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(id)),
            gain,
        }
        .into()
    };
    run(&mut two[0], &[track(2, "Vocal"), level(2, 0.25)]);
    run(&mut two[1], &[track(2, "Bass"), level(2, 0.75)]);
    let state = meet(&mut two);
    assert_eq!(names(&state), ["Bass", "Kick", "Vocal"]);
    assert_eq!(state.mixer.strip(named(&state, "Vocal")).gain, 0.25);
    assert_eq!(state.mixer.strip(named(&state, "Bass")).gain, 0.75);
}

#[test]
fn two_items_added_at_once_are_both_there() {
    let mut two = copies::<2>(&[track(1, "Kick"), item(1, 1, 0.0)]);
    run(&mut two[0], &[item(2, 1, 10.0)]);
    run(&mut two[1], &[item(2, 1, 20.0)]);
    assert_eq!(starts(&meet(&mut two), TrackId(1)), [0.0, 10.0, 20.0]);
}

/// Splitting an item makes one: two people splitting two items at once
/// each keep both halves of theirs.
#[test]
fn two_items_split_at_once_keep_all_their_halves() {
    let mut two = copies::<2>(&[track(1, "Kick"), item(1, 1, 0.0), item(2, 1, 10.0)]);
    let split = |id: u64, at: f64| -> ProjectAction {
        ItemAction::SplitItem {
            id: ItemId(id),
            at,
            new_id: ItemId(3),
        }
        .into()
    };
    run(&mut two[0], &[split(1, 0.5)]);
    run(&mut two[1], &[split(2, 10.5)]);
    let state = meet(&mut two);
    assert_eq!(starts(&state, TrackId(1)), [0.0, 0.5, 10.0, 10.5]);
    assert!(state.items.all().iter().all(|item| (item.length - 0.5).abs() < 1e-9));
}

/// A track lost to another's goes to its new number with all it has: its
/// items (their numbers lost too, or not), its folder's children, its
/// sends, its effects and its automation; and the other's keeps its own.
#[test]
fn a_track_takes_what_it_has_with_it() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    let volume = |id: u64, value: f64| -> ProjectAction {
        AutomationAction::AddEnvelope {
            envelope: Envelope {
                points: vec![curve::Point::new(0.0, value)],
                ..Envelope::new(EnvelopeId(id), Target::Volume(TrackId(2)))
            },
        }
        .into()
    };
    let to_kick = |id: u64| -> ProjectAction {
        RoutingAction::AddSend {
            send: Send::to_track(SendId(id), TrackId(2), TrackId(1)),
        }
        .into()
    };
    run(
        &mut two[0],
        &[
            track(2, "Vocal"),
            item(1, 2, 1.0),
            item(2, 2, 2.0),
            item(3, 2, 3.0),
            to_kick(1),
            effect(1, Owner::Track(TrackId(2)), "eq"),
            effect(2, Owner::Track(TrackId(2)), "comp"),
            volume(1, 0.25),
        ],
    );
    run(
        &mut two[1],
        &[
            track(2, "Bass"),
            item(1, 2, 10.0),
            to_kick(1),
            effect(1, Owner::Track(TrackId(2)), "reverb"),
            volume(1, 0.75),
        ],
    );
    let state = meet(&mut two);
    let (vocal, bass) = (named(&state, "Vocal"), named(&state, "Bass"));
    assert_eq!(starts(&state, vocal), [1.0, 2.0, 3.0]);
    assert_eq!(starts(&state, bass), [10.0]);
    let effects = |track: TrackId| -> Vec<signal::BlockKind> {
        let chain = state.effects.chain(Owner::Track(track)).expect("its effects");
        chain
            .lanes
            .iter()
            .flat_map(|layer| &layer.blocks)
            .map(|block| block.kind.clone())
            .collect()
    };
    let kinds = |kinds: &[&str]| -> Vec<signal::BlockKind> { kinds.iter().map(|kind| signal::BlockKind::Signal((*kind).into())).collect() };
    assert_eq!(effects(vocal), kinds(&["eq", "comp"]));
    assert_eq!(effects(bass), kinds(&["reverb"]));
    for (track, value) in [(vocal, 0.25), (bass, 0.75)] {
        assert_eq!(state.routing.sends_from(track).count(), 1);
        let target = Target::Volume(track).address();
        let envelope = state.automation.on(&target).expect("its volume's envelope");
        assert_eq!(envelope.points.iter().map(|point| point.value).collect::<Vec<_>>(), [value]);
    }
}

/// A folder lost with what's in it is a folder with the same in it.
#[test]
fn a_folder_keeps_what_is_in_it() {
    let inside = |id: u64, name: &str| -> ProjectAction {
        TrackAction::AddTrack {
            track: Track {
                parent: Some(TrackId(2)),
                ..Track::new(TrackId(id), name)
            },
        }
        .into()
    };
    let mut two = copies::<2>(&[track(1, "Click")]);
    run(&mut two[0], &[track(2, "Drums"), inside(3, "Kick"), inside(4, "Snare")]);
    run(&mut two[1], &[track(2, "Vocals"), inside(3, "Lead")]);
    let state = meet(&mut two);
    assert_eq!(names(&state), ["Click", "Drums", "Kick", "Lead", "Snare", "Vocals"]);
    for (name, folder) in [("Kick", "Drums"), ("Snare", "Drums"), ("Lead", "Vocals")] {
        let parent = state.tracks.get(named(&state, name)).and_then(|track| track.parent);
        assert_eq!(parent, Some(named(&state, folder)), "{name} is in {folder}");
    }
}

/// What there is one of on a track (its automation mode) comes out right on
/// both, whichever of the tracks and of the modes the document kept: the
/// more somebody does before it, the later theirs counts.
#[test]
fn each_track_keeps_the_mode_set_on_it() {
    for busy in 0..2 {
        let mut two = copies::<2>(&[track(1, "Kick")]);
        for (n, (name, mode)) in [("Vocal", automation::Mode::Read), ("Bass", automation::Mode::Touch)]
            .into_iter()
            .enumerate()
        {
            run(&mut two[n], &[track(2, name)]);
            if n == busy {
                run(&mut two[n], &[item(1, 1, 1.0), item(2, 1, 2.0)]);
            }
            let owner = automation::ModeOwner::Track(TrackId(2));
            run(&mut two[n], &[AutomationAction::SetTrackMode { owner, mode }.into()]);
        }
        let state = meet(&mut two);
        let mode = |name: &str| state.automation.modes().mode_of(automation::ModeOwner::Track(named(&state, name)));
        assert_eq!((mode("Vocal"), mode("Bass")), (automation::Mode::Read, automation::Mode::Touch));
    }
}

/// Two effects at once on one track are both on it, and a marker and a
/// region (which share their numbers) at once are both on the ruler.
#[test]
fn effects_and_marks_made_at_once_are_both_there() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    let marker: ProjectAction = MarkerAction::AddMarker {
        marker: Marker::new(MarkId(1), 1.0, "Stop"),
    }
    .into();
    let region: ProjectAction = MarkerAction::AddRegion {
        region: Region::new(MarkId(1), 2.0, 4.0, "Verse"),
    }
    .into();
    run(&mut two[0], &[effect(1, Owner::Track(TrackId(1)), "eq"), region]);
    run(&mut two[1], &[effect(1, Owner::Track(TrackId(1)), "comp"), marker]);
    let state = meet(&mut two);
    let chain = state.effects.chain(Owner::Track(TrackId(1))).expect("the effects");
    assert_eq!(chain.lanes.iter().map(|layer| layer.blocks.len()).sum::<usize>(), 2);
    assert!(state.effects.block(1).is_some(), "one of them is still effect 1");
    assert_eq!(
        state.marks.markers().iter().map(|mark| mark.name.as_str()).collect::<Vec<_>>(),
        ["Stop"]
    );
    assert_eq!(
        state.marks.regions().iter().map(|mark| mark.name.as_str()).collect::<Vec<_>>(),
        ["Verse"]
    );
}

#[test]
fn three_people_at_once_all_keep_theirs() {
    let mut three = copies::<3>(&[track(1, "Kick")]);
    for (copy, (name, at)) in three.iter_mut().zip([("Vocal", 1.0), ("Bass", 2.0), ("Keys", 3.0)]) {
        run(copy, &[track(2, name), item(1, 2, at)]);
    }
    let state = meet(&mut three);
    assert_eq!(names(&state), ["Bass", "Keys", "Kick", "Vocal"]);
    for (name, at) in [("Vocal", 1.0), ("Bass", 2.0), ("Keys", 3.0)] {
        assert_eq!(starts(&state, named(&state, name)), [at], "{name}'s item");
    }
}

/// However the changes arrive (late, twice, the last first), each thing is
/// there once and every copy agrees.
#[test]
fn order_and_repeats_make_no_difference() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    let edits = |copy: &mut LoroProject, name: &str, at: f64| -> Vec<Vec<u8>> {
        [vec![track(2, name)], vec![item(1, 2, at)], vec![item(2, 2, at + 1.0)]]
            .iter()
            .map(|step| copy.execute_all(step).expect("the edit is taken"))
            .collect()
    };
    let ones = edits(&mut two[0], "Vocal", 1.0);
    let twos = edits(&mut two[1], "Bass", 10.0);
    for n in [2, 0, 0, 1, 2] {
        two[0].receive(&[twos[n].clone()]).expect("changes");
    }
    two[1]
        .receive(&[ones[1].clone(), ones[2].clone(), ones[0].clone(), ones[1].clone()])
        .expect("changes");
    let state = meet(&mut two);
    assert_eq!(names(&state), ["Bass", "Kick", "Vocal"]);
    assert_eq!(starts(&state, named(&state, "Vocal")), [1.0, 2.0]);
    assert_eq!(starts(&state, named(&state, "Bass")), [10.0, 11.0]);
}

/// Somebody who saw a track took it out, and its number was used again:
/// that's what they meant, and nothing comes back.
#[test]
fn what_was_replaced_on_purpose_stays_replaced() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    run(&mut two[0], &[track(2, "Vocal")]);
    assert_eq!(names(&meet(&mut two)), ["Kick", "Vocal"]);
    run(&mut two[1], &[TrackAction::RemoveTrack { id: TrackId(2) }.into()]);
    assert_eq!(names(&meet(&mut two)), ["Kick"]);
    run(&mut two[0], &[track(2, "Keys")]);
    meet(&mut two);
    run(&mut two[1], &[TrackAction::RemoveTrack { id: TrackId(2) }.into(), track(2, "Bass")]);
    assert_eq!(names(&meet(&mut two)), ["Bass", "Kick"]);
}

/// Somebody who made a track of the same number and took it back empties
/// the number: ours goes back where it was, with what it has.
#[test]
fn a_track_somebody_else_made_and_took_back_doesnt_take_ours() {
    for theirs in 0..2 {
        let mut two = copies::<2>(&[track(1, "Kick")]);
        let ours = 1 - theirs;
        run(&mut two[ours], &[track(2, "Vocal"), item(1, 2, 1.0)]);
        run(&mut two[theirs], &[track(2, "Bass")]);
        run(&mut two[theirs], &[ProjectAction::History(HistoryAction::Undo)]);
        let state = meet(&mut two);
        assert_eq!(names(&state), ["Kick", "Vocal"]);
        assert_eq!(starts(&state, named(&state, "Vocal")), [1.0]);
    }
}

/// Putting it back is no step of anybody's: undone, what each made is still
/// there. (Its number is somebody else's by now, and Loro would empty it.)
#[test]
fn undo_after_putting_back_takes_nothing_of_anybodys() {
    for back in 0..2 {
        let mut two = copies::<2>(&[track(1, "Kick")]);
        run(&mut two[0], &[track(2, "Vocal")]);
        run(&mut two[1], &[track(2, "Bass")]);
        let both = meet(&mut two);
        // Whose was put back: the one that isn't number 2 any more.
        let ours = if back == 0 { "Vocal" } else { "Bass" };
        if named(&both, ours) == TrackId(2) {
            continue;
        }
        // Refused, or nothing to see: either is right.
        let _ = two[back].execute_all(&[ProjectAction::History(HistoryAction::Undo)]);
        assert_eq!(names(&meet(&mut two)), ["Bass", "Kick", "Vocal"]);
    }
}

/// A track made and taken back, whose number somebody else's has since:
/// done again, or a removed one undone, it comes back beside theirs. Theirs
/// keeps its items, whichever numbers they have, and what's edited of it
/// after stays too, whatever is taken back next.
#[test]
fn a_step_taken_back_comes_beside_what_took_its_number() {
    let [undo, redo] = [HistoryAction::Undo, HistoryAction::Redo].map(|step| [ProjectAction::History(step)]);
    let vocal = [track(2, "Vocal"), item(1, 2, 1.0)];
    let remove: [ProjectAction; 1] = [TrackAction::RemoveTrack { id: TrackId(2) }.into()];
    let called = |name: &str| -> [ProjectAction; 1] {
        let name = name.into();
        [TrackAction::RenameTrack { id: TrackId(2), name }.into()]
    };
    for (away, back, again) in [(&undo, &redo, &undo), (&remove, &undo, &redo)] {
        for theirs in [1, 7] {
            let mut two = copies::<2>(&[track(1, "Kick")]);
            run(&mut two[0], &vocal);
            run(&mut two[0], away);
            assert_eq!(names(&meet(&mut two)), ["Kick"]);
            run(&mut two[1], &[track(2, "Bass"), item(theirs, 2, 10.0)]);
            run(&mut two[1], &called("Synth"));
            meet(&mut two);
            run(&mut two[0], back);
            let state = meet(&mut two);
            assert_eq!(names(&state), ["Kick", "Synth", "Vocal"], "{away:?} {theirs}");
            assert_eq!(starts(&state, named(&state, "Synth")), [10.0], "{away:?} {theirs}");
            assert_eq!(starts(&state, named(&state, "Vocal")), [1.0], "{away:?} {theirs}");

            run(&mut two[1], &called("Pad"));
            meet(&mut two);
            let _ = two[0].execute_all(again);
            let state = meet(&mut two);
            assert_eq!(starts(&state, named(&state, "Pad")), [10.0], "{away:?} {theirs}");
        }
    }
}

/// What a copy puts back is only in it: it's handed over once, for the
/// others, and with it they have it all.
#[test]
fn what_was_put_back_is_handed_over_once() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    run(&mut two[0], &[track(2, "Vocal")]);
    run(&mut two[1], &[track(2, "Bass")]);
    let [first, second] = &mut two;
    let (ones, twos) = (owed(first, second).unwrap(), owed(second, first).unwrap());
    first.receive(&[twos]).unwrap();
    second.receive(&[ones]).unwrap();
    let back: Vec<Option<Vec<u8>>> = two.iter_mut().map(LoroProject::take_put_back).collect();
    assert_eq!(back.iter().flatten().count(), 1, "one of the two lost theirs");
    for (n, update) in back.into_iter().enumerate() {
        if let Some(update) = update {
            two[1 - n].receive(&[update]).unwrap();
        }
    }
    for copy in &mut two {
        assert_eq!(names(&copy.state()), ["Bass", "Kick", "Vocal"]);
        assert_eq!(copy.take_put_back(), None);
    }
}

/// Two layers put at once on a track both had, its first effects: both are
/// there with what's on them.
#[test]
fn layers_made_at_once_on_a_track_both_had_are_both_there() {
    let layer = |name: &str, block: u64, kind: &str| -> Vec<ProjectAction> {
        let on_kick = |action: signal::ChainAction| -> ProjectAction {
            EffectsAction {
                owner: Owner::Track(TrackId(1)),
                action,
            }
            .into()
        };
        vec![
            on_kick(signal::ChainAction::AddLayer {
                layer: signal::Layer {
                    name: name.into(),
                    ..signal::Layer::default()
                },
                at: None,
            }),
            on_kick(signal::ChainAction::AddBlock {
                layer: name.into(),
                block: signal::Block::new(block.to_string(), signal::BlockKind::Signal(kind.into())),
                at: None,
            }),
        ]
    };
    // Whichever's chain is the document's, the other's second effect names a
    // layer that isn't there until it's put back.
    for more in 0..2 {
        let mut two = copies::<2>(&[track(1, "Kick")]);
        run(&mut two[0], &layer("Crush", 1, "comp"));
        run(&mut two[1], &layer("Room", 1, "reverb"));
        let second = EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: signal::ChainAction::AddBlock {
                layer: ["Crush", "Room"][more].into(),
                block: signal::Block::new("2", signal::BlockKind::Signal("eq".into())),
                at: None,
            },
        };
        run(&mut two[more], &[second.into()]);
        let state = meet(&mut two);
        let chain = state.effects.chain(Owner::Track(TrackId(1))).expect("the effects");
        let mut layers: Vec<(&str, usize)> = chain.lanes.iter().map(|layer| (layer.name.as_str(), layer.blocks.len())).collect();
        layers.sort_unstable();
        assert_eq!(layers, [("Crush", 2 - more), (signal::MAIN, 0), ("Room", 1 + more)]);
    }
    let mut two = copies::<2>(&[track(1, "Kick")]);
    run(&mut two[0], &layer("Crush", 1, "comp"));
    run(&mut two[1], &layer("Room", 1, "reverb"));
    let state = meet(&mut two);
    let chain = state.effects.chain(Owner::Track(TrackId(1))).expect("the effects");
    for (name, kind) in [("Crush", "comp"), ("Room", "reverb")] {
        let layer = chain
            .lanes
            .iter()
            .find(|layer| layer.name == name)
            .unwrap_or_else(|| panic!("{name} is there"));
        let kinds: Vec<_> = layer.blocks.iter().map(|block| block.kind.clone()).collect();
        assert_eq!(kinds, [signal::BlockKind::Signal(kind.into())]);
    }
}

/// A track lost with its effects, one of its layers not on theirs: every
/// effect goes with it, and a macro on two of them still moves both.
#[test]
fn a_track_takes_every_layer_with_it() {
    let on = |action: signal::ChainAction| -> ProjectAction {
        EffectsAction {
            owner: Owner::Track(TrackId(2)),
            action,
        }
        .into()
    };
    let into = |layer: &str, block: u64, kind: &str| {
        on(signal::ChainAction::AddBlock {
            layer: layer.into(),
            block: signal::Block::new(block.to_string(), signal::BlockKind::Signal(kind.into())),
            at: None,
        })
    };
    let crush = on(signal::ChainAction::AddLayer {
        layer: signal::Layer {
            name: "Crush".into(),
            ..signal::Layer::default()
        },
        at: None,
    });
    let mut two = copies::<2>(&[track(1, "Kick")]);
    run(
        &mut two[0],
        &[track(2, "Vocal"), crush, into("Crush", 1, "eq"), into("Crush", 2, "comp")],
    );
    run(&mut two[1], &[track(2, "Bass"), into(signal::MAIN, 1, "reverb")]);
    let state = meet(&mut two);
    let kinds = |name: &str| -> Vec<signal::BlockKind> {
        let chain = state.effects.chain(Owner::Track(named(&state, name))).expect("its effects");
        chain
            .lanes
            .iter()
            .flat_map(|layer| &layer.blocks)
            .map(|block| block.kind.clone())
            .collect()
    };
    let signal = |kind: &str| signal::BlockKind::Signal(kind.into());
    assert_eq!(kinds("Vocal"), [signal("eq"), signal("comp")]);
    assert_eq!(kinds("Bass"), [signal("reverb")]);
}

/// Marks put at once on two tracks share their numbers too: both are there.
#[test]
fn marks_made_at_once_on_two_tracks_are_both_there() {
    let region = |track: u64, note: &str| -> ProjectAction {
        marker::TrackMarkAction::AddTrackRegion {
            track: TrackId(track),
            region: marker::TrackRegion {
                id: MarkId(1),
                start: 1.0,
                end: 2.0,
                kind: marker::EditKind::Note,
                origin: marker::Origin::default(),
                note: note.into(),
            },
        }
        .into()
    };
    let mut two = copies::<2>(&[track(1, "Kick"), track(2, "Snare")]);
    run(&mut two[0], &[region(1, "Early")]);
    run(&mut two[1], &[region(2, "Late")]);
    let state = meet(&mut two);
    let notes = |track: u64| -> Vec<String> {
        let marks = state.track_marks.tracks().find(|(on, _)| *on == TrackId(track));
        marks.map_or_else(Vec::new, |(_, marks)| {
            marks.regions.iter().map(|region| region.note.clone()).collect()
        })
    };
    assert_eq!((notes(1), notes(2)), (vec!["Early".to_owned()], vec!["Late".to_owned()]));
}

/// An item leveled as its number is lost is leveled under the new one.
#[test]
fn a_leveled_items_curves_go_with_it() {
    let leveled = |item: u64, db: f64| -> ProjectAction {
        let point = serde_json::json!([{ "t": 0.0, "db": db }]);
        let action = serde_json::json!({
            "action": "set_leveled_item",
            "track": 1,
            "leveled": { "item": item, "curves": { "de_ess": [], "de_breath": [], "ride": point, "gate": [] } },
        });
        ProjectAction::Levelers(serde_json::from_value(action).expect("a leveler's action"))
    };
    let mut two = copies::<2>(&[track(1, "Vocal"), item(1, 1, 0.0), leveled(1, -1.0)]);
    run(&mut two[0], &[item(2, 1, 10.0), leveled(2, -10.0)]);
    run(&mut two[1], &[item(2, 1, 20.0)]);
    let state = meet(&mut two);
    let leveler = state.levelers.leveler(TrackId(1)).expect("it's leveled");
    let ride = |at: f64| {
        let item = state.items.on(TrackId(1)).find(|item| item.position == at).expect("the item");
        leveler.items.get(&item.id).map(|leveled| {
            assert_eq!(leveled.item, item.id);
            leveled.curves.ride[0].db
        })
    };
    assert_eq!((ride(0.0), ride(10.0)), (Some(-1.0), Some(-10.0)));
}

/// A file changed outside and the song here, each with a new thing of one
/// number: both are there.
#[test]
fn a_change_of_two_sides_keeps_what_both_made() {
    let base = LoroProject::state(&copies::<1>(&[track(1, "Kick")])[0]);
    let ours = base.apply_all(&[track(2, "Vocal"), item(1, 2, 1.0)]).unwrap();
    let theirs = base.apply_all(&[track(2, "Bass")]).unwrap();
    let both = crate::merged(&base, &ours, &theirs);
    assert_eq!(names(&both), ["Bass", "Kick", "Vocal"]);
    assert_eq!(starts(&both, named(&both, "Vocal")), [1.0]);
    // From nothing too: neither copy has heard of the other's peer first.
    let empty = ProjectState::default();
    let ours_alone = empty.apply_all(&[track(1, "Vocal")]).unwrap();
    let theirs_alone = empty.apply_all(&[track(1, "Bass")]).unwrap();
    assert_eq!(names(&crate::merged(&empty, &ours_alone, &theirs_alone)), ["Bass", "Vocal"]);
    let theirs_first = crate::merged_with_theirs_first(&base, &ours, &theirs);
    assert_eq!(names(&theirs_first).len(), names(&both).len(), "nothing less of either");
    let made: Vec<_> = theirs
        .tracks
        .all()
        .iter()
        .filter(|track| base.tracks.get(track.id).is_none())
        .collect();
    assert!(!made.is_empty());
    for track in made {
        assert_eq!(
            theirs_first.tracks.get(track.id).map(|now| &now.name),
            Some(&track.name),
            "under its own number"
        );
    }
    assert_eq!(crate::merged(&base, &ours, &base), ours);
    assert_eq!(crate::merged(&base, &base, &theirs), theirs);
}

/// Nothing lost: taking changes in writes nothing of this copy's.
#[test]
fn taking_changes_in_writes_nothing_when_nothing_is_lost() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    run(&mut two[0], &[track(2, "Vocal")]);
    run(&mut two[1], &[item(1, 1, 1.0)]);
    let update = owed(&two[1], &two[0]).expect("an item");
    let mut both = LoroProject::new(3);
    both.import_all(&[two[0].snapshot(), update.clone()]).expect("the two");
    two[0].receive(&[update]).expect("changes");
    assert!(owed(&both, &two[0]).is_none(), "it took the item in");
    assert!(owed(&two[0], &both).is_none(), "and made no change of its own");
}

/// An item with a second take on lane 2, of a voice whose notes are known.
fn two_takes() -> Vec<ProjectAction> {
    let mut song = vec![track(1, "Lead")];
    let mut lead = Item::new(ItemId(1), TrackId(1), "audio", 0.0, 4.0);
    let text = |text: &str| item::KindValue::Text(text.into());
    let data = [("source", "b.wav"), ("tune:1", "as sung"), ("tune:2", "as sung")];
    let data = data.map(|(name, value)| (name.into(), text(value))).into_iter().collect();
    lead.takes = vec![item::Take::new(comping::LaneId(2), 0.5, data)];
    song.push(ItemAction::AddItem { item: lead }.into());
    song.push(lane(2));
    song
}

/// A lane of the item's own, for a take.
fn lane(id: u64) -> ProjectAction {
    ProjectAction::Lanes(project::lanes::LaneAction {
        owner: project::lanes::Owner::Item(ItemId(1)),
        action: comping::CompingAction::AddLane {
            lane: comping::Lane::new(comping::LaneId(id), id.to_string()),
            at: None,
        },
    })
}

fn take_of(copy: &LoroProject) -> item::Take {
    copy.state().items.get(ItemId(1)).unwrap().takes[0].clone()
}

/// `copy`'s take with a field of its data changed.
fn tuned(copy: &mut LoroProject, name: &str, to: &str) {
    let mut take = take_of(copy);
    take.data.insert(name.into(), item::KindValue::Text(to.into()));
    run(copy, &[ItemAction::SetTake { id: ItemId(1), take }.into()]);
}

#[test]
fn a_take_tuned_rated_and_marked_at_once_keeps_all_of_it() {
    let mut copies: [LoroProject; 3] = copies(&two_takes());
    let lane = comping::LaneId(2);
    tuned(&mut copies[0], "tune:1", "up");
    tuned(&mut copies[1], "tune:2", "down");
    let rating = Some(item::Rating::Up(4));
    let rate = ItemAction::RateTake {
        id: ItemId(1),
        lane,
        rating,
    };
    run(&mut copies[2], &[rate.into()]);
    let state = meet(&mut copies);
    let take = &state.items.get(ItemId(1)).unwrap().takes[0];
    let text = |name: &str| match take.data.get(name) {
        Some(item::KindValue::Text(text)) => text.to_string(),
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!((text("tune:1"), text("tune:2")), ("up".into(), "down".into()));
    assert_eq!((take.offset, take.rating), (0.5, rating));

    // A step back is that person's own.
    run(&mut copies[0], &[ProjectAction::History(HistoryAction::Undo)]);
    let take = take_of(&copies[0]);
    assert_eq!(take.data.get("tune:1"), Some(&item::KindValue::Text("as sung".into())));
    assert_eq!(take.data.get("tune:2"), Some(&item::KindValue::Text("down".into())));
}

/// Two people each put a take of their own where one was: one of the two is
/// there, whole, never a mix. One rates the item's own take as the other
/// marks it, the first either does with it: both are kept.
#[test]
fn takes_made_at_once_are_never_a_mix() {
    let mut two: [LoroProject; 2] = copies(&[two_takes(), vec![lane(3)]].concat());
    let mut made = Vec::new();
    for (copy, name) in two.iter_mut().zip(["x", "y"]) {
        let text = item::KindValue::Text(name.into());
        let data = [("source".to_owned(), text.clone()), (format!("tune:{name}"), text)];
        let offset = if name == "x" { 1.0 } else { 2.0 };
        let mut take = item::Take::new(comping::LaneId(2), offset, data.into_iter().collect());
        take.color = Some(if name == "x" { 0x123456 } else { 0xabcdef });
        let clear = ItemAction::ClearTake {
            id: ItemId(1),
            lane: comping::LaneId(2),
        };
        run(copy, &[clear.into()]);
        let set = ItemAction::SetTake {
            id: ItemId(1),
            take: take.clone(),
        };
        run(copy, &[set.into()]);
        made.push(take);
    }
    let (id, own) = (ItemId(1), comping::LaneId(3));
    let rating = Some(item::Rating::Up(4));
    run(&mut two[0], &[ItemAction::RateTake { id, lane: own, rating }.into()]);
    let marker = item::TakeMarker {
        length: Some(0.25),
        id: item::TakeMarkerId(1),
        at: 0.5,
        name: "breath".into(),
        color: None,
    };
    run(&mut two[1], &[ItemAction::AddTakeMarker { id, lane: own, marker }.into()]);
    let state = meet(&mut two);
    let item = state.items.get(id).unwrap();
    assert!(made.contains(item.take(comping::LaneId(2)).unwrap()), "{:?}", item.takes);
    let own = item.take(own).unwrap();
    assert_eq!((own.rating, own.markers.len()), (rating, 1));
    assert_eq!(own.markers[0].length, Some(0.25));
}

/// A document from before takes had fields of their own holds them as one
/// value: read the same, and changed from there.
#[test]
fn an_older_documents_takes_are_read_and_changed() {
    let mut made = LoroProject::new(100);
    run(&mut made, &two_takes());
    let takes = made.state().items.get(ItemId(1)).unwrap().takes.clone();
    // As it was written then.
    let record = made
        .doc
        .get_map(crate::ITEMS)
        .get("1")
        .unwrap()
        .into_container()
        .unwrap()
        .into_map()
        .unwrap();
    let loro::LoroValue::Map(fields) = record.get_value() else {
        panic!("a record")
    };
    for key in fields.keys().filter(|key| key.starts_with(crate::OWN_TAKE)) {
        record.delete(key).unwrap();
    }
    let older = serde_json::to_value(&takes).unwrap();
    record.insert(crate::TAKES, crate::to_loro(&older)).unwrap();
    made.doc.commit();
    let whole = made.snapshot();
    let mut copies: [LoroProject; 2] = std::array::from_fn(|n| {
        let mut copy = LoroProject::new(n as u64 + 1);
        copy.import_all(std::slice::from_ref(&whole)).expect("it opens");
        copy
    });
    assert_eq!(copies[0].state().items.get(ItemId(1)).unwrap().takes, takes);
    tuned(&mut copies[0], "tune:1", "up");
    tuned(&mut copies[1], "tune:2", "down");
    let merged = meet(&mut copies).items.get(ItemId(1)).unwrap().takes[0].clone();
    for (name, to) in [("tune:1", "up"), ("tune:2", "down"), ("source", "b.wav")] {
        assert_eq!(merged.data.get(name), Some(&item::KindValue::Text(to.into())), "{name}");
    }

    // Removed, it's gone; made again, it has nothing of what was there.
    let lane = comping::LaneId(2);
    run(&mut copies[0], &[ItemAction::ClearTake { id: ItemId(1), lane }.into()]);
    assert!(copies[0].state().items.get(ItemId(1)).unwrap().takes.is_empty());
    let source = item::KindValue::Text("c.wav".into());
    let new = item::Take::new(lane, 0.0, [("source".into(), source)].into_iter().collect());
    let again = ItemAction::SetTake {
        id: ItemId(1),
        take: new.clone(),
    };
    run(&mut copies[0], &[again.into()]);
    assert_eq!(meet(&mut copies).items.get(ItemId(1)).unwrap().takes, [new]);
}

/// One takes a layer away (or renames it) while the other puts an effect in
/// it: the effect is in the first layer, not nowhere. A layer made by that
/// name later doesn't take it back in one copy only.
#[test]
fn an_effect_put_in_a_layer_that_goes_is_in_the_first() {
    let kick = Owner::Track(TrackId(1));
    let on_kick = |action: signal::ChainAction| -> ProjectAction { EffectsAction { owner: kick, action }.into() };
    let crush = || {
        on_kick(signal::ChainAction::AddLayer {
            layer: signal::Layer {
                name: "Crush".into(),
                ..signal::Layer::default()
            },
            at: None,
        })
    };
    let mut two = copies::<2>(&[track(1, "Kick"), effect(1, kick, "eq"), crush()]);
    run(&mut two[0], &[on_kick(signal::ChainAction::RemoveLayer { layer: "Crush".into() })]);
    run(
        &mut two[1],
        &[on_kick(signal::ChainAction::AddBlock {
            layer: "Crush".into(),
            block: signal::Block::new("2", signal::BlockKind::Signal("comp".into())),
            at: None,
        })],
    );
    let layers = |state: &ProjectState| -> Vec<(String, usize)> {
        let chain = state.effects.chain(kick).expect("the effects");
        chain.lanes.iter().map(|layer| (layer.name.clone(), layer.blocks.len())).collect()
    };
    assert_eq!(layers(&meet(&mut two)), [(signal::MAIN.to_string(), 2)]);
    run(&mut two[0], &[crush()]);
    assert_eq!(layers(&meet(&mut two)), [(signal::MAIN.to_string(), 2), ("Crush".to_string(), 0)]);
}

/// Somebody else's change arriving while one compares two mixes: the mix
/// being heard was taken for the one from before, which was gone.
#[test]
fn a_change_from_elsewhere_leaves_a_compare_able_to_go_back() {
    use mix_snapshot::{SnapshotAction, SnapshotId};
    let id = SnapshotId(1);
    let level = |gain: f64| -> ProjectAction {
        MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain,
        }
        .into()
    };
    let take = SnapshotAction::TakeSnapshot {
        id,
        name: "Quiet".into(),
        scope: None,
        only: None,
        parent: None,
    };
    let [mut ours, mut theirs] = copies::<2>(&[track(1, "Kick"), level(0.25), take.into(), level(0.75)]);
    let compare: ProjectAction = SnapshotAction::CompareSnapshot { id }.into();
    let kick = |copy: &LoroProject| copy.state().mixer.strip(TrackId(1)).gain;
    run(&mut ours, std::slice::from_ref(&compare));
    assert_eq!(kick(&ours), 0.25, "the snapshot, heard");
    // A track read whole, and an item read alone.
    for theirs_made in [track(2, "Bass"), item(1, 1, 4.0)] {
        run(&mut theirs, &[theirs_made]);
        let update = owed(&theirs, &ours).expect("their change");
        ours.receive(&[update]).expect("a change");
        assert_eq!(kick(&ours), 0.25, "still heard");
    }
    run(&mut ours, std::slice::from_ref(&compare));
    assert_eq!(kick(&ours), 0.75, "the mix as it was");
    assert_eq!(names(&ours.state()), ["Bass", "Kick"]);
    // Undone, a compare isn't in progress any more: the next one starts.
    run(&mut ours, std::slice::from_ref(&compare));
    run(&mut ours, &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(kick(&ours), 0.75);
    run(&mut ours, std::slice::from_ref(&compare));
    assert_eq!(kick(&ours), 0.25, "heard again");
}

#[test]
fn two_effect_copies_keep_their_own_automation_items_and_curves() {
    use automation::{AutomationItem, AutomationItemAction, AutomationItemId, Pool, PoolId};
    use effect_chains::BlockId;
    let mut two = copies::<2>(&[track(1, "Kick")]);
    for (copy, (kind, at, value)) in two.iter_mut().zip([("eq", 1.0, 0.2), ("comp", 2.0, 0.8)]) {
        let target = Target::Parameter {
            slot: BlockId(1),
            index: 0,
        };
        let envelope = Envelope::new(EnvelopeId(1), target);
        let pool = Pool {
            id: PoolId(1),
            length: 1.0,
            points: vec![curve::Point::new(0.0, value)],
        };
        let item = AutomationItem::new(AutomationItemId(1), envelope.id, pool.id, at, 1.0);
        run(
            copy,
            &[
                effect(1, Owner::Track(TrackId(1)), kind),
                AutomationAction::AddEnvelope { envelope }.into(),
                AutomationItemAction::AddPool { pool }.into(),
                AutomationItemAction::AddAutomationItem { item }.into(),
            ],
        );
    }
    let state = meet(&mut two);
    let items = &state.automation_items;
    assert_eq!(items.items().len(), 2);
    assert_eq!(items.pools().len(), 2);
    for block in &state.effects.chain(Owner::Track(TrackId(1))).unwrap().lanes[0].blocks {
        let target = Target::Parameter {
            slot: BlockId(block.id.parse().unwrap()),
            index: 0,
        };
        let envelope = state.automation.on(&target.address()).unwrap();
        let item = items.on(envelope.id).next().unwrap();
        let (at, value) = if block.kind == signal::BlockKind::Signal("eq".into()) {
            (1.0, 0.2)
        } else {
            (2.0, 0.8)
        };
        assert_eq!(item.at, at);
        assert_eq!(items.pool(item.pool).unwrap().points[0].value, value);
    }
}

#[test]
fn moving_an_item_preserves_a_concurrent_take_edit_through_undo() {
    let mut pair: [LoroProject; 2] = copies(&two_takes());
    let movement = ItemAction::MoveItem {
        id: ItemId(1),
        track: TrackId(1),
        position: 0.001,
    };
    run(&mut pair[0], &[movement.into()]);
    tuned(&mut pair[1], "tune:1", "up");
    let joined = meet(&mut pair);
    let moved = joined.items.get(ItemId(1)).unwrap();
    assert_eq!(moved.position, 0.001);
    assert_eq!(moved.takes[0].data.get("tune:1"), Some(&item::KindValue::Text("up".into())));
    run(&mut pair[0], &[ProjectAction::History(HistoryAction::Undo)]);
    let back = pair[0].state();
    let item = back.items.get(ItemId(1)).unwrap();
    assert_eq!(item.position, 0.0);
    assert_eq!(item.takes, moved.takes);
}

#[test]
fn volume_lock_reaches_another_person_and_undo_is_one_step() {
    let id = TrackId(1).into();
    let mut pair = copies::<2>(&[track(1, "Drums")]);
    run(
        &mut pair[0],
        &[MixerAction::SetVolumeLocked {
            id,
            locked: true,
            level: None,
        }
        .into()],
    );
    assert!(meet(&mut pair).mixer.strip(TrackId(1)).volume_locked);
    let change = MixerAction::SetVolume { id, gain: 0.2 }.into();
    assert!(pair[1].execute_all(core::slice::from_ref(&change)).is_err());
    run(&mut pair[0], &[ProjectAction::History(HistoryAction::Undo)]);
    assert!(!meet(&mut pair).mixer.strip(TrackId(1)).volume_locked);
    run(&mut pair[1], &[change]);
    assert_eq!(meet(&mut pair).mixer.strip(TrackId(1)).gain, 0.2);
}

#[test]
fn what_scripts_keep_reaches_another_person_key_by_key_and_is_undone() {
    let keep = |key: &str, value: &str| {
        ProjectAction::from(script_state::ScriptStateAction::SetScriptState {
            track: Some(TrackId(1)),
            section: "tuner".into(),
            key: key.into(),
            value: value.into(),
        })
    };
    let mut pair = copies::<2>(&[track(1, "Drums")]);
    run(&mut pair[0], &[keep("low", "110")]);
    run(&mut pair[1], &[keep("high", "880")]);
    let state = meet(&mut pair).script_state;
    let at = |state: &script_state::ScriptState, key: &str| state.get(Some(TrackId(1)), "tuner", key).map(str::to_owned);
    assert_eq!(
        (at(&state, "low").as_deref(), at(&state, "high").as_deref()),
        (Some("110"), Some("880"))
    );
    run(&mut pair[0], &[ProjectAction::History(HistoryAction::Undo)]);
    let state = meet(&mut pair).script_state;
    assert_eq!((at(&state, "low"), at(&state, "high").as_deref()), (None, Some("880")));
}

#[test]
fn two_people_fill_the_clip_grid_and_each_slot_is_whose_it_is() {
    use clip_grid::{Clip, ClipGridAction, Follow, FollowTo, SceneId};
    let scene = |id, name: &str| {
        ProjectAction::from(ClipGridAction::AddScene {
            id: SceneId(id),
            name: name.into(),
            at: Some(0),
        })
    };
    let clip = |scene, item| {
        ProjectAction::from(ClipGridAction::SetClip {
            clip: Clip::new(TrackId(1), SceneId(scene), ItemId(item)),
        })
    };
    let item = |id| {
        ProjectAction::from(ItemAction::AddItem {
            item: item::Item::new(ItemId(id), TrackId(1), "audio", id as f64, 1.0),
        })
    };
    let mut pair = copies::<2>(&[track(1, "Drums"), item(1), item(2), scene(1, "Verse")]);
    run(&mut pair[0], &[scene(2, "Chorus"), clip(2, 1)]);
    let follow = ProjectAction::from(ClipGridAction::SetClipFollow {
        track: TrackId(1),
        scene: SceneId(1),
        follow: Some(Follow {
            after_bars: Some(4),
            to: FollowTo::Next,
        }),
    });
    run(&mut pair[1], &[scene(3, "Bridge"), clip(1, 2), follow]);
    let grid = meet(&mut pair).clip_grid;
    // Both put theirs on top.
    assert_eq!(grid.scenes().iter().map(|scene| scene.id.0).collect::<Vec<_>>(), [2, 3, 1]);
    assert_eq!(
        grid.clips().map(|clip| (clip.scene.0, clip.item.0)).collect::<Vec<_>>(),
        [(1, 2), (2, 1)]
    );
    // One takes the item away while the other fills a slot with it.
    run(&mut pair[0], &[ItemAction::RemoveItem { id: ItemId(2) }.into()]);
    run(&mut pair[1], &[clip(3, 2)]);
    let grid = meet(&mut pair).clip_grid;
    assert_eq!(grid.clips().map(|clip| clip.item.0).collect::<Vec<_>>(), [1]);
    run(&mut pair[0], &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(
        meet(&mut pair).clip_grid.clips().count(),
        3,
        "the item is back, and what was made of it"
    );
}

/// What Ana (copy 0) and Ben (copy 1) say about the mix, and an agent in
/// Ana's window.
mod comments {
    use comment::{Comment, CommentAction, Moment, Writer};
    use tempo_map::TempoAction;

    use super::*;

    fn ana() -> Writer {
        Writer::person(1, "Ana")
    }

    fn ben() -> Writer {
        Writer::person(2, "Ben")
    }

    fn claude() -> Writer {
        Writer::agent("Claude")
    }

    fn undo(copy: &mut LoroProject) {
        run(copy, &[ProjectAction::History(HistoryAction::Undo)]);
    }

    fn say(copy: &mut LoroProject, comment: &Comment) {
        run(copy, &[CommentAction::AddComment { comment: comment.clone() }.into()]);
    }

    fn said(state: &ProjectState) -> Vec<&str> {
        state.comments.all().iter().map(|comment| comment.text.as_str()).collect()
    }

    fn at(seconds: f64) -> Moment {
        Moment::at(seconds)
    }

    #[test]
    fn a_comment_left_on_the_phone_is_at_the_desk_and_its_answer_comes_back() {
        let mut pair = copies::<2>(&[track(1, "Snare")]);
        let lost = Comment::new(ana(), 1, at(9.2), "Snare gets lost").about(Some(TrackId(1)));
        say(&mut pair[0], &lost);
        assert_eq!(said(&meet(&mut pair)), ["Snare gets lost"]);
        // Both at once: he answers and ticks it, she says it better.
        run(
            &mut pair[1],
            &[
                CommentAction::AddComment {
                    comment: lost.reply(ben(), 2, "Up 1.5 dB"),
                }
                .into(),
                CommentAction::SetCommentDone {
                    id: lost.id.clone(),
                    done: true,
                    by: ben(),
                }
                .into(),
            ],
        );
        run(
            &mut pair[0],
            &[CommentAction::EditComment {
                id: lost.id.clone(),
                text: "Snare gets lost in the chorus".into(),
                by: ana(),
            }
            .into()],
        );
        let state = meet(&mut pair);
        assert_eq!(said(&state), ["Snare gets lost in the chorus", "Up 1.5 dB"]);
        let thread = state.comments.thread(&lost.id).unwrap();
        assert!(thread.comment.done);
        assert_eq!((thread.last().by.name.as_str(), thread.comment.track), ("Ben", Some(TrackId(1))));
    }

    #[test]
    fn many_people_at_the_same_place_at_once_all_stay() {
        let mut room = copies::<4>(&[track(1, "Drums")]);
        for round in 0..5 {
            for (n, copy) in room.iter_mut().enumerate() {
                let who = Writer::person(n as u64 + 1, "Someone");
                say(copy, &Comment::new(who, round, at(3.0), "Louder"));
            }
        }
        assert_eq!(meet(&mut room).comments.threads().count(), 20);
    }

    #[test]
    fn an_undo_takes_back_ones_own_words_and_nobody_elses() {
        let mut pair = copies::<2>(&[track(1, "Drums")]);
        let hers = Comment::new(ana(), 1, at(4.0), "Kick is clicky");
        say(&mut pair[0], &hers);
        meet(&mut pair);
        say(&mut pair[1], &hers.reply(ben(), 2, "Which one?"));
        say(&mut pair[1], &Comment::new(ben(), 3, at(8.0), "Love this fill"));
        meet(&mut pair);
        undo(&mut pair[0]);
        // What he answered stands on its own, where hers was.
        let state = meet(&mut pair);
        assert_eq!(said(&state), ["Which one?", "Love this fill"]);
        assert_eq!(state.comments.all()[0].at.seconds, 4.0);
        assert!(
            pair[0].execute_all(&[ProjectAction::History(HistoryAction::Undo)]).is_err(),
            "nothing more of hers"
        );
        run(&mut pair[0], &[ProjectAction::History(HistoryAction::Redo)]);
        let state = meet(&mut pair);
        assert_eq!(said(&state), ["Kick is clicky", "Which one?", "Love this fill"]);
        assert_eq!(state.comments.threads().count(), 2, "his answer answers it again");
    }

    #[test]
    fn a_persons_undo_leaves_what_an_agent_wrote_in_their_window() {
        let mut pair = copies::<2>(&[track(1, "Drums")]);
        let hers = Comment::new(ana(), 1, at(4.0), "Drums are quiet");
        say(&mut pair[0], &hers);
        let louder = |gain| {
            MixerAction::SetVolume {
                id: TrackId(1).into(),
                gain,
            }
            .into()
        };
        // On its own: no step, so her undo is the one before it.
        run(&mut pair[0], &[louder(0.5)]);
        say(&mut pair[0], &hers.reply(claude(), 2, "Up a little"));
        undo(&mut pair[0]);
        let state = meet(&mut pair);
        assert_eq!(state.mixer.strip(TrackId(1)).gain, 1.0);
        assert_eq!(said(&state), ["Drums are quiet", "Up a little"]);
        // In a batch with what it changed: the change goes back, its words stay.
        let more = CommentAction::AddComment {
            comment: hers.reply(claude(), 3, "Up a lot"),
        };
        run(&mut pair[0], &[louder(0.9), more.into()]);
        undo(&mut pair[0]);
        let state = meet(&mut pair);
        assert_eq!(state.mixer.strip(TrackId(1)).gain, 1.0);
        assert_eq!(said(&state), ["Drums are quiet", "Up a little", "Up a lot"]);
        run(&mut pair[0], &[ProjectAction::History(HistoryAction::Redo)]);
        let state = meet(&mut pair);
        assert_eq!((state.mixer.strip(TrackId(1)).gain, state.comments.all().len()), (0.9, 3));
        // And her own undo further back takes her words, not the agent's.
        undo(&mut pair[0]);
        undo(&mut pair[0]);
        assert_eq!(said(&meet(&mut pair)), ["Up a little", "Up a lot"]);
    }

    fn redo(copy: &mut LoroProject) {
        run(copy, &[ProjectAction::History(HistoryAction::Redo)]);
    }

    /// Only an agent's words are out of a person's undo: what the person did
    /// to its comment goes back, and where it is follows the song.
    #[test]
    fn a_persons_undo_takes_back_what_they_did_to_an_agents_comment() {
        let mut pair = copies::<2>(&[
            track(1, "Drums"),
            track(2, "Bass"),
            timebase::TimebaseAction::SetProjectTimebase {
                timebase: timebase::Timebase::Beats,
            }
            .into(),
        ]);
        let theirs = Comment::new(claude(), 1, at(4.0), "Is this the take?").about(Some(TrackId(2)));
        say(&mut pair[0], &theirs);
        let now = |copy: &LoroProject| copy.state().comments.get(&theirs.id).cloned().expect("still there");

        let tick = CommentAction::SetCommentDone {
            id: theirs.id.clone(),
            done: true,
            by: ana(),
        };
        run(&mut pair[0], &[tick.into()]);
        undo(&mut pair[0]);
        assert!(!now(&pair[0]).done, "her tick is hers to take back");

        run(&mut pair[0], &[TrackAction::RemoveTrack { id: TrackId(2) }.into()]);
        assert_eq!(now(&pair[0]).track, None);
        undo(&mut pair[0]);
        assert_eq!(now(&pair[0]).track, Some(TrackId(2)));

        run(&mut pair[0], &[TempoAction::SetSongTempo { bpm: 60.0 }.into()]);
        assert_eq!((now(&pair[0]).at.seconds, now(&pair[0]).at.beat), (8.0, Some(8.0)));
        undo(&mut pair[0]);
        assert_eq!((now(&pair[0]).at.seconds, now(&pair[0]).at.beat), (4.0, Some(8.0)));
        assert_eq!(said(&meet(&mut pair)), ["Is this the take?"]);
    }

    #[test]
    fn an_agents_answer_answers_again_once_the_comment_is_done_again() {
        let mut pair = copies::<2>(&[track(1, "Drums")]);
        let hers = Comment::new(ana(), 1, at(4.0), "Drums are quiet");
        say(&mut pair[0], &hers);
        say(&mut pair[0], &hers.reply(claude(), 2, "Up a little"));
        undo(&mut pair[0]);
        assert_eq!(said(&meet(&mut pair)), ["Up a little"]);
        redo(&mut pair[0]);
        let state = meet(&mut pair);
        assert_eq!(said(&state), ["Drums are quiet", "Up a little"]);
        assert_eq!(state.comments.threads().count(), 1, "one comment and its answer");
    }

    /// An agent's script is a group: with nothing but words in it there's no
    /// step, so her undo is still the one before it.
    #[test]
    fn an_agents_words_in_a_group_are_no_step() {
        let mut pair = copies::<2>(&[track(1, "Drums")]);
        let volume = |gain| {
            let id = TrackId(1).into();
            MixerAction::SetVolume { id, gain }.into()
        };
        run(&mut pair[0], &[volume(0.5)]);
        let steps = pair[0].undo_count();
        pair[0].begin_group();
        say(&mut pair[0], &Comment::new(claude(), 1, at(1.0), "One"));
        say(&mut pair[0], &Comment::new(claude(), 2, at(2.0), "Two"));
        pair[0].end_group();
        assert_eq!(pair[0].undo_count(), steps);
        // With a change after its words, the change alone is the step.
        pair[0].begin_group();
        say(&mut pair[0], &Comment::new(claude(), 3, at(3.0), "Three"));
        run(&mut pair[0], &[volume(0.6)]);
        run(&mut pair[0], &[volume(0.7)]);
        say(&mut pair[0], &Comment::new(claude(), 4, at(4.0), "Four"));
        pair[0].end_group();
        assert_eq!(pair[0].undo_count(), steps + 1);
        let gain = |copy: &LoroProject| copy.state().mixer.strip(TrackId(1)).gain;
        undo(&mut pair[0]);
        assert_eq!(gain(&pair[0]), 0.5);
        undo(&mut pair[0]);
        assert_eq!(gain(&pair[0]), 1.0);
        assert_eq!(said(&meet(&mut pair)), ["One", "Two", "Three", "Four"]);
    }

    #[test]
    fn a_tempo_changed_by_one_while_another_comments_leaves_the_comment_on_its_beat() {
        let mut pair = copies::<2>(&[
            track(1, "Drums"),
            timebase::TimebaseAction::SetProjectTimebase {
                timebase: timebase::Timebase::Beats,
            }
            .into(),
        ]);
        run(&mut pair[0], &[TempoAction::SetSongTempo { bpm: 60.0 }.into()]);
        say(&mut pair[1], &Comment::new(ben(), 1, at(4.0), "Here"));
        let was = pair[1].state().comments.all()[0].at;
        assert_eq!(was.beat, Some(8.0), "120 when he said it");
        let state = meet(&mut pair);
        assert_eq!(
            (state.comments.all()[0].at.seconds, state.comments.all()[0].at.beat),
            (8.0, Some(8.0))
        );
    }

    #[test]
    fn a_comment_about_a_track_that_goes_stays_about_none() {
        let mut pair = copies::<2>(&[track(1, "Drums"), track(2, "Bass")]);
        say(&mut pair[0], &Comment::new(ana(), 1, at(4.0), "Too loud").about(Some(TrackId(2))));
        meet(&mut pair);
        run(&mut pair[1], &[TrackAction::RemoveTrack { id: TrackId(2) }.into()]);
        let state = meet(&mut pair);
        assert_eq!((said(&state), state.comments.all()[0].track), (vec!["Too loud"], None));
        undo(&mut pair[1]);
        assert_eq!(meet(&mut pair).comments.all()[0].track, Some(TrackId(2)));
    }
}

#[test]
fn author_undo_cannot_take_a_track_another_person_recorded_on() {
    let mut people = copies::<2>(&[track(1, "One")]);
    run(&mut people[0], &[track(2, "New")]);
    meet(&mut people);
    run(&mut people[1], &[item(1, 2, 0.)]);
    let before = meet(&mut people);
    let undo = ProjectAction::History(HistoryAction::Undo);
    let version = people[0].version();
    assert_eq!(
        people[0].execute_all(std::slice::from_ref(&undo)),
        Err(project::ProjectError::Project(project::ProjectRefusal::TrackInUse {
            track: TrackId(2),
            by: 2
        }))
    );
    assert_eq!(people[0].version(), version);
    assert_eq!(people[0].undo_count(), 1);
    assert_eq!(meet(&mut people), before);
    run(&mut people[1], &[undo.clone()]);
    meet(&mut people);
    run(&mut people[0], &[undo]);
    assert!(meet(&mut people).tracks.get(TrackId(2)).is_none());
}

#[test]
fn author_undo_after_reconnect_preserves_newer_fields_and_unrelated_redo() {
    let mut people = copies::<2>(&[track(1, "One"), track(2, "Two")]);
    let name = |id, s: &str| {
        ProjectAction::from(TrackAction::RenameTrack {
            id: TrackId(id),
            name: s.into(),
        })
    };
    let volume = |gain| {
        ProjectAction::from(MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain,
        })
    };
    run(&mut people[0], &[name(1, "First"), name(2, "Second"), volume(0.2)]);
    meet(&mut people);
    run(&mut people[1], &[name(1, "Later"), volume(0.7)]);
    meet(&mut people);
    run(&mut people[0], &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(names(&meet(&mut people)), ["Later", "Two"]);
    assert_eq!(people[0].state().mixer.strip(TrackId(1)).gain, 0.7);
    run(&mut people[1], &[track(3, "Third")]);
    meet(&mut people);
    run(&mut people[0], &[ProjectAction::History(HistoryAction::Redo)]);
    assert_eq!(names(&meet(&mut people)), ["Later", "Second", "Third"]);
    assert_eq!(people[0].state().mixer.strip(TrackId(1)).gain, 0.7);
}

#[test]
fn author_undo_allows_a_new_local_edit_and_redo_after_the_remote_one() {
    let mut pair = copies::<2>(&[track(1, "One")]);
    let rename = |s: &str| {
        ProjectAction::from(TrackAction::RenameTrack {
            id: TrackId(1),
            name: s.into(),
        })
    };
    run(&mut pair[0], &[rename("Mine")]);
    meet(&mut pair);
    run(&mut pair[1], &[rename("Theirs")]);
    meet(&mut pair);
    run(&mut pair[0], &[rename("Later")]);
    run(&mut pair[0], &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(names(&meet(&mut pair)), ["Theirs"]);
    run(&mut pair[0], &[ProjectAction::History(HistoryAction::Redo)]);
    assert_eq!(names(&meet(&mut pair)), ["Later"]);
}
#[test]
fn author_undo_after_restart() {
    let [mut copy] = copies(&[track(1, "One")]);
    run(&mut copy, &[track(2, "New")]);
    let mut again = LoroProject::restore(copy.author(), &[copy.snapshot()]).unwrap();
    run(&mut again, &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(names(&again.state()), ["One"]);
}

#[test]
fn author_undo_across_restarts_keeps_grouping_and_redo() {
    let [mut copy] = copies(&[track(1, "One")]);
    copy.begin_group();
    run(&mut copy, &[track(2, "Piano")]);
    run(&mut copy, &[track(3, "Voice")]);
    copy.end_group();
    let mut again = LoroProject::restore(copy.author(), &[copy.snapshot()]).unwrap();
    run(&mut again, &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(names(&again.state()), ["One"]);
    let mut third = LoroProject::restore(again.author(), &[again.snapshot()]).unwrap();
    run(&mut third, &[ProjectAction::History(HistoryAction::Redo)]);
    assert_eq!(names(&third.state()), ["One", "Piano", "Voice"]);
    run(&mut third, &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(names(&third.state()), ["One"]);
}

#[test]
fn author_undo_after_restart_belongs_to_the_window_not_the_sync_peer() {
    let mut pair = copies::<2>(&[track(1, "One")]);
    pair[0].remember_as(301);
    pair[1].remember_as(302);
    let name = |s: &str| {
        ProjectAction::from(TrackAction::RenameTrack {
            id: TrackId(1),
            name: s.into(),
        })
    };
    run(&mut pair[0], &[name("Mine"), track(2, "Piano")]);
    meet(&mut pair);
    run(&mut pair[1], &[name("Theirs")]);
    meet(&mut pair);
    let mut again = LoroProject::restore(55, &[pair[0].snapshot()]).unwrap();
    let undo = ProjectAction::History(HistoryAction::Undo);
    assert!(again.execute_all(std::slice::from_ref(&undo)).is_err());
    again.remember_as(301);
    run(&mut again, &[undo]);
    assert_eq!(names(&again.state()), ["Theirs"]);
    let mut third = LoroProject::restore(56, &[again.snapshot()]).unwrap();
    third.remember_as(301);
    run(&mut third, &[ProjectAction::History(HistoryAction::Redo)]);
    assert_eq!(names(&third.state()), ["Piano", "Theirs"]);
}

#[test]
fn author_undo_after_restart_still_protects_another_persons_recording() {
    let mut pair = copies::<2>(&[track(1, "One")]);
    run(&mut pair[0], &[track(2, "Piano")]);
    meet(&mut pair);
    run(&mut pair[1], &[item(1, 2, 0.)]);
    let before = meet(&mut pair);
    let mut again = LoroProject::restore(55, &[pair[0].snapshot()]).unwrap();
    again.remember_as(1);
    assert!(again.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).is_err());
    assert_eq!(again.state(), before);
}

#[test]
fn personal_stack_discards_redo_only_for_a_new_local_edit() {
    let [mut copy] = copies(&[track(1, "Drums")]);
    let level = |gain| {
        ProjectAction::from(MixerAction::SetVolume {
            id: TrackId(1).into(),
            gain,
        })
    };
    let undo = ProjectAction::History(HistoryAction::Undo);
    let redo = ProjectAction::History(HistoryAction::Redo);
    let open = |doc: &LoroProject, peer| {
        let mut copy = LoroProject::restore(peer, &[doc.snapshot()]).unwrap();
        copy.remember_as(1);
        copy
    };
    run(&mut copy, &[level(0.2)]);
    run(&mut copy, &[level(0.3)]);
    let mut again = open(&copy, 8);
    run(&mut again, std::slice::from_ref(&undo));
    assert_eq!(again.state().mixer.strip(TrackId(1)).gain, 0.2);
    run(&mut again, std::slice::from_ref(&undo));
    assert_eq!(again.state().mixer.strip(TrackId(1)).gain, 1.);
    let mut third = open(&again, 9);
    run(&mut third, std::slice::from_ref(&redo));
    assert_eq!(third.state().mixer.strip(TrackId(1)).gain, 0.2);
    run(&mut third, &[level(0.4)]);
    assert!(third.execute_all(std::slice::from_ref(&redo)).is_err());
    let mut last = open(&third, 10);
    assert!(last.execute_all(&[redo]).is_err());
    run(&mut last, &[undo]);
    assert_eq!(last.state().mixer.strip(TrackId(1)).gain, 0.2);
}
