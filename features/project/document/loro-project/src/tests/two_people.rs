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

fn track(id: u64, name: &str) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(TrackId(id), name),
    }
    .into()
}

/// An item on `track`, told apart by where it starts.
fn item(id: u64, track: u64, at: f64) -> ProjectAction {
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
fn copies<const N: usize>(song: &[ProjectAction]) -> [LoroProject; N] {
    let mut made = LoroProject::new(100);
    made.execute_all(song).expect("the song builds");
    let whole = made.snapshot();
    std::array::from_fn(|n| {
        let mut copy = LoroProject::new(n as u64 + 1);
        copy.import_all(std::slice::from_ref(&whole)).expect("the song opens");
        copy
    })
}

fn run(copy: &mut LoroProject, actions: &[ProjectAction]) {
    copy.execute_all(actions).expect("the edit is taken");
}

/// What `to` lacks of `from`, or none.
fn owed(from: &LoroProject, to: &LoroProject) -> Option<Vec<u8>> {
    from.updates_since(&to.version()).expect("a version")
}

/// Everybody sends everybody what they lack until nobody lacks anything;
/// the project every copy then reads.
fn meet(copies: &mut [LoroProject]) -> ProjectState {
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
fn names(state: &ProjectState) -> Vec<&str> {
    let mut names: Vec<&str> = state.tracks.all().iter().map(|track| track.name.as_str()).collect();
    names.sort_unstable();
    names
}

fn named(state: &ProjectState, name: &str) -> TrackId {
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

/// Putting it back is a step of this copy's own: undone, ours is gone and
/// theirs is untouched.
#[test]
fn undo_after_putting_back_leaves_the_others_alone() {
    let mut two = copies::<2>(&[track(1, "Kick")]);
    run(&mut two[0], &[track(2, "Vocal")]);
    run(&mut two[1], &[track(2, "Bass")]);
    let both = meet(&mut two);
    // Whose was put back: the one that isn't number 2 any more.
    let (back, stayed) = if named(&both, "Vocal") == TrackId(2) {
        (1, "Vocal")
    } else {
        (0, "Bass")
    };
    run(&mut two[back], &[ProjectAction::History(HistoryAction::Undo)]);
    assert_eq!(
        names(&meet(&mut two)),
        if stayed == "Vocal" { ["Kick", "Vocal"] } else { ["Bass", "Kick"] }
    );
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
