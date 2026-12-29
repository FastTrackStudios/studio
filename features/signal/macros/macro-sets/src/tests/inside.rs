//! A folder's macros: of its own effects, or of those of the tracks in it.

use item::ItemId;
use mixer::PanMode;
use routing::{Channels, Destination, RoutingAction, Send, SendId};

use super::*;

/// Whose effects and faders `cell` moves, beside the track's own.
fn elsewhere(cell: &Cell) -> BTreeSet<signal::Owner> {
    cell.knob.targets.iter().filter_map(|target| target.on).collect()
}

/// A kick with a compressor on each of two microphones, and none on itself.
fn two_mics() -> Song {
    song()
        .folder("Kick")
        .track("Kick In")
        .effect("comp", &[("threshold", -20.0)])
        .track("Kick Out")
        .effect("comp", &[("threshold", -10.0)])
}

fn owner(song: &Song, track: &str) -> signal::Owner {
    song.owner(track).into()
}

#[test]
fn a_folder_with_no_effects_moves_those_of_the_tracks_in_it() {
    let sets = sets();
    let mut song = two_mics();
    let punch = song.cell(&sets, "Kick", "Punch");
    assert!(punch.adds.is_none());
    assert_eq!(
        elsewhere(&punch),
        BTreeSet::from(["Kick In", "Kick Out"].map(|track| owner(&song, track)))
    );
    // Where the first of them is.
    assert_eq!(punch.knob.value.get(), 20.0 / 32.0);
    song.turn(&sets, "Kick", "Punch", 1.0);
    let threshold = |track: &str| song.value(&song.blocks(track, "comp")[0], "threshold");
    assert_eq!([threshold("Kick In"), threshold("Kick Out")], [Some(-32.0), Some(-22.0)]);
    song.turn(&sets, "Kick", "Punch", 20.0 / 32.0);
    let threshold = |track: &str| song.value(&song.blocks(track, "comp")[0], "threshold");
    assert_eq!([threshold("Kick In"), threshold("Kick Out")], [Some(-20.0), Some(-10.0)]);
}

#[test]
fn a_muted_track_in_it_is_left_alone() {
    let sets = sets();
    let song = two_mics().muted();
    let punch = song.cell(&sets, "Kick", "Punch");
    assert_eq!(elsewhere(&punch), BTreeSet::from([owner(&song, "Kick In")]));
}

#[test]
fn so_is_a_track_in_a_muted_folder() {
    let sets = sets();
    let song = song()
        .folder("Kick")
        .folder("Mics")
        .muted()
        .track("Kick In")
        .effect("comp", &[("threshold", -20.0)]);
    let punch = song.cell(&sets, "Kick", "Punch");
    assert!(punch.adds.is_some() && elsewhere(&punch).is_empty());
    // With the folder itself muted what is in it is still its own to set.
    let song = two_mics();
    let id = StripId::from(TrackId(1));
    let mut muted = song.clone();
    muted.apply(&[MixerAction::SetMute { id, muted: true }.into()]);
    assert_eq!(muted.cell(&sets, "Kick", "Punch"), song.cell(&sets, "Kick", "Punch"));
}

#[test]
fn its_own_effect_comes_before_those_in_it() {
    let sets = sets();
    let song = song()
        .folder("Kick")
        .effect("comp", &[("threshold", -8.0)])
        .track("Kick In")
        .effect("comp", &[("threshold", -20.0)]);
    let punch = song.cell(&sets, "Kick", "Punch");
    assert!(elsewhere(&punch).is_empty());
    assert_eq!(punch.knob.value.get(), 8.0 / 20.0);
}

/// A whole kit's compressor is one over all of it, not its kick's.
#[test]
fn a_set_that_is_of_its_own_effects_only_leaves_those_in_it() {
    let mut sets = Sets::factory();
    let kit = |own: bool| format!("name Kit\ntracks (kit)\nown_only {own}\nmacros (punch)");
    let song = song().folder("Kit").track("Kick").effect("comp", &[("threshold", -20.0)]);
    sets.add("drums", &kit(false)).expect("it reads");
    assert_eq!(elsewhere(&song.cell(&sets, "Kit", "Punch")).len(), 1);
    sets.add("drums", &kit(true)).expect("it reads");
    let punch = song.cell(&sets, "Kit", "Punch");
    assert!(punch.adds.is_some() && elsewhere(&punch).is_empty());
}

/// All of a parallel copy is squashed: how much of it there is, is its fader.
#[test]
fn a_parallel_copy_on_its_own_track_is_turned_by_its_fader() {
    let sets = sets();
    let mut song = song()
        .folder("Kick")
        .track("Kick In")
        .track("Kick Squash")
        .mixed(|id| MixerAction::SetVolume { id, gain: 0.5 })
        .effect("comp", &[("threshold", -40.0)])
        .called("Squash");
    let thick = song.cell(&sets, "Kick", "Thick");
    assert!(thick.adds.is_none());
    assert_eq!(thick.shown.expect("the parallel compressor").block.0, 1);
    assert_eq!(elsewhere(&thick), BTreeSet::from([owner(&song, "Kick Squash")]));
    assert!(close(thick.knob.value.get(), 0.5 / 0.9), "{:?}", thick.knob.value);
    song.turn(&sets, "Kick", "Thick", 1.0);
    let gain = song.project.mixer.strip(TrackId(3)).gain;
    assert!(close(gain, 0.9), "{gain}");
    // The compressor on it is no other macro's.
    assert!(song.cell(&sets, "Kick", "Punch").adds.is_some());
}

/// Beside the folder, and sent to by nothing but what is in it.
#[test]
fn a_track_that_only_its_tracks_are_sent_to_is_its_own_too() {
    let mut song = song()
        .folder("Kick")
        .track("Kick In")
        .outside()
        .track("Smash")
        .track("Plate")
        .track("Snare");
    let ids = ["Kick In", "Snare", "Smash", "Plate"].map(|name| match song.owner(name) {
        Owner::Track(id) => id,
        other => panic!("{other:?}"),
    });
    let [kick, snare, smash, plate] = ids;
    for (n, (from, to)) in [(kick, smash), (kick, plate), (snare, plate)].into_iter().enumerate() {
        let to = Destination::Track {
            track: to,
            channels: Channels::STEREO,
        };
        let send = Send::new(SendId(n as u64 + 1), from, to);
        song.apply(&[RoutingAction::AddSend { send }.into()]);
    }
    let place = Place::of(&song.project, song.owner("Kick")).expect("there");
    let inside: Vec<&str> = place.inside.iter().map(|track| track.name).collect();
    assert_eq!(inside, ["Kick In", "Smash"]);
}

#[test]
fn a_place_is_a_strip_with_its_folders_names() {
    let song = song().folder("Drums").folder("Kick").track("In");
    let place = Place::of(&song.project, song.owner("In")).expect("there");
    assert_eq!(place.names, ["In", "Kick", "Drums"]);
    assert!(place.inside.is_empty() && !place.is_master());
    for none in [
        Owner::Track(TrackId(9)),
        Owner::Item(ItemId(1)),
        Owner::Input(TrackId(1)),
        Owner::Monitoring,
    ] {
        assert_eq!(Place::of(&song.project, none), None, "{none:?}");
    }
}

/// Only a strip that pans both its sides can be made narrower.
#[test]
fn width_is_there_where_the_strip_has_it() {
    let sets = sets();
    let mut song = song().track("Kick");
    assert!(song.page(&sets, "Kick").cell("Width").is_none());
    song = song.mixed(|id| MixerAction::SetPanMode {
        id,
        mode: Some(PanMode::StereoPan),
    });
    let width = song.cell(&sets, "Kick", "Width");
    assert_eq!((width.knob.value.get(), width.adds), (1.0, None));
    song.turn(&sets, "Kick", "Width", 0.25);
    assert_eq!(song.project.mixer.strip(TrackId(1)).width, 0.25);
}
