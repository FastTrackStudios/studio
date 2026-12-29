//! The old `daw-edit/src/drums.rs` tests (`6985ad98f`), their expectations
//! unchanged: the drums preset read by the general rules gives what the
//! drum code gave. Then the same rules on a material with no drum words.

use editing::{ClassLabel, ClassSpec, Preset};
use track::{Track, TrackId, Tracks};

use super::*;
use crate::presets::{OTHER, TOMS, drums};

fn lane(label: &str) -> ClassLabel {
    ClassLabel::new(label)
}

fn class(preset: &Preset, name: &str) -> String {
    class_of_name(preset, name).map_or_else(|| OTHER.to_owned(), |c| c.label.0.clone())
}

#[test]
fn the_folder_decides_before_the_name() {
    let p = drums();
    assert_eq!(lane_of_track(&p, "In", &["SUM", "Kick", "Drums"]), Some(&lane("Kick")));
    assert_eq!(lane_of_track(&p, "Trig", &["Snare", "Drums"]), Some(&lane("Snare")));
}

#[test]
fn the_kit_folder_claims_nothing() {
    let p = drums();
    assert_eq!(lane_of_track(&p, "Hi-Hat", &["Drums"]), Some(&lane(OTHER)));
    assert_eq!(lane_of_track(&p, "T2 Close", &["Drums"]), Some(&lane(TOMS)));
}

#[test]
fn fts_abbreviations_read_exactly() {
    let p = drums();
    assert_eq!(class(&p, "K In"), "Kick");
    assert_eq!(class(&p, "S-Buzz"), "Snare");
    // `DrumFamily::Tom`: tom 3, in the toms' lane.
    assert_eq!(p.lane_of(&lane(&class(&p, "T3"))), &lane(TOMS));
    assert_eq!(class(&p, "Overheads"), OTHER);
}

#[test]
fn a_trigger_is_a_whole_token() {
    let p = drums();
    assert!(is_key_name(&p, "T3 Trig"));
    assert!(!is_key_name(&p, "Trigate"));
    // `tom_number("Close T2") == Some(2)`.
    assert_eq!(class_of_any_token(&p, "Close T2").map(|c| c.label.0.as_str()), Some("Tom 2"));
}

#[test]
fn a_kit_outscores_a_folder_of_stems() {
    let p = drums();
    let kit = score_group(
        &p,
        &[("Kick", true), ("K In", false), ("Snare", true), ("S Top", false), ("T1", false)],
    );
    let stems = score_group(&p, &[("Kick", false), ("Snare", false), ("Drums", false), ("Room", false)]);
    assert!(kit > stems);
}

#[test]
fn the_drum_lanes_are_drawn_other_toms_snare_kick_and_only_the_drums_detect() {
    let p = drums();
    assert_eq!(lanes(&p), [lane(OTHER), lane(TOMS), lane("Snare"), lane("Kick")]);
    assert!(!detects(&p, &lane(OTHER)));
    assert!(detects(&p, &lane(TOMS)) && detects(&p, &lane("Kick")));
    assert!(splits_members(&p, &lane(TOMS)) && !splits_members(&p, &lane("Snare")));
    assert!(is_parked_name(&p, "Snare Unused"));
}

#[test]
fn the_shipped_presets_are_found_by_name() {
    assert_eq!(presets::named("drums").map(|p| p.classes.len()), Some(drums().classes.len()));
    assert!(presets::named("plain").is_some());
    assert!(presets::named("kazoo").is_none());
}

/// Nothing here knows a drum: a bass's DI and amp read by a bass preset.
#[test]
fn a_material_with_no_drum_words_reads_by_its_own_preset() {
    let bass = Preset {
        name: "bass".into(),
        classes: vec![ClassSpec {
            tokens: vec!["di".into(), "amp".into()],
            contains: vec!["bass".into()],
            ..ClassSpec::new("Note")
        }],
        group_folders: vec!["bass".into()],
        key_tokens: vec!["di".into()],
        ..Preset::default()
    };
    assert_eq!(lane_of_track(&bass, "Amp", &["Bass"]), Some(&lane("Note")));
    assert_eq!(lane_of_track(&bass, "Click A", &["Bass"]), None);
    assert!(is_key_name(&bass, "Bass DI"));
    // The drum words mean nothing to it.
    assert_eq!(lane_of_track(&bass, "Kick In", &[]), None);
    let group = score_group(&bass, &[("DI", false), ("Amp", false)]);
    assert_eq!(group.lanes, 1);
    assert_eq!(group.members, 2);
}

#[test]
fn a_kit_folder_is_read_into_a_group() {
    use track::{Track, TrackAction, TrackId, Tracks};
    let rows = [
        (1, "Bass", None),
        (2, "Drums", None),
        (3, "Kick", Some(2)),
        (4, "In", Some(3)),
        (5, "Trig", Some(3)),
        (6, "Toms", Some(2)),
        (7, "T1", Some(6)),
        (8, "Trig", Some(6)),
        (9, "T1 Trig", Some(8)),
        (10, "Cymbals", Some(2)),
        (11, "OHs", Some(10)),
        (12, "Hi Hat", Some(10)),
        (13, "Rooms", Some(2)),
        (14, "Snare", Some(2)),
        (15, "Bottom", Some(14)),
        (16, "Empty", Some(2)),
    ];
    let tracks = rows.iter().fold(Tracks::default(), |tracks, (id, name, parent)| {
        tracks
            .apply(&TrackAction::AddTrack {
                track: Track {
                    parent: parent.map(TrackId),
                    ..Track::new(TrackId(*id), *name)
                },
            })
            .expect("a track")
    });
    let preset = presets::drums();
    assert_eq!(kit::kit_folder(&preset, &tracks), Some(TrackId(2)));
    let made = kit::group_of_folder(editing::EditGroupId(1), preset, &tracks, TrackId(2), &|id| id != TrackId(16));
    let read: Vec<(u64, &str, bool)> = made.tracks.iter().map(|t| (t.track.0, t.classes[0].as_str(), t.key)).collect();
    assert_eq!(
        read,
        [
            (4, "Kick", false),
            (5, "Kick", true),
            (7, "Tom 1", false),
            (9, "Tom 1", true),
            (11, "Other", false),
            (12, "Hi-hat", false),
            (13, "Other", false),
            (15, "Snare", false),
        ]
    );
}

#[test]
fn percussion_is_read_by_instrument_and_a_kit_stays_a_kit() {
    let track = |id: u64, name: &str, parent: Option<u64>| Track {
        parent: parent.map(TrackId),
        ..Track::new(TrackId(id), name)
    };
    let tracks = Tracks::from_tracks([
        track(1, "Perc", None),
        track(2, "Shaker", Some(1)),
        track(3, "Conga L", Some(1)),
        track(4, "Conga R", Some(1)),
        track(5, "Weird Thing", Some(1)),
        track(6, "Claps", None),
        track(7, "Drums", None),
        track(8, "Kick In", Some(7)),
        track(9, "Tambourine", Some(7)),
    ]);
    let made = |folder: u64| {
        kit::group_of_folder(
            editing::EditGroupId(1),
            kit::preset_of(&tracks, TrackId(folder)),
            &tracks,
            TrackId(folder),
            &|_| true,
        )
    };
    let read = |folder: u64| {
        made(folder)
            .tracks
            .iter()
            .map(|t| (t.track.0, t.classes[0].as_str().to_owned()))
            .collect::<Vec<_>>()
    };
    let expect = |of: &[(u64, &str)]| of.iter().map(|(id, class)| (*id, (*class).to_owned())).collect::<Vec<_>>();
    assert_eq!(read(1), expect(&[(2, "Shaker"), (3, "Congas"), (4, "Congas"), (5, "Hits")]));
    assert!(
        made(1)
            .tracks
            .iter()
            .all(|t| made(1).preset.class(&t.classes[0]).is_some_and(|class| class.detects)),
        "every one is listened for"
    );
    assert_eq!(read(6), expect(&[(6, "Claps")]), "a track on its own");
    assert_eq!(kit::preset_of(&tracks, TrackId(7)).name, "drums");
    assert_eq!(kit::preset_of(&tracks, TrackId(8)).name, "drums", "a kick on its own too");
}

#[test]
fn a_percussion_folder_is_percussion_whatever_is_in_it() {
    let track = |id, name: &str, parent: Option<u64>| track::Track {
        parent: parent.map(TrackId),
        ..track::Track::new(TrackId(id), name)
    };
    let tracks = Tracks::from_tracks([
        track(1, "Percussion", None),
        track(2, "Stomps", Some(1)),
        track(3, "Kick Loop", Some(1)),
        track(4, "Extras", None),
        track(5, "Stomps", Some(4)),
        track(6, "Shaker", Some(4)),
    ]);
    assert_eq!(kit::preset_of(&tracks, TrackId(1)).name, "percussion");
    assert_eq!(kit::preset_of(&tracks, TrackId(4)).name, "percussion", "a stomp is no tom");
}

/// Percussion beside the kit's mics, in no folder of its own, or in one
/// numbered; the kit's own claps and cowbell stay.
#[test]
fn what_was_played_over_a_kit_stays_out_of_it() {
    let track = |id, name: &str, parent: Option<u64>| track::Track {
        parent: parent.map(TrackId),
        ..track::Track::new(TrackId(id), name)
    };
    let tracks = Tracks::from_tracks([
        track(1, "Drums", None),
        track(2, "Kick", Some(1)),
        track(3, "Claps", Some(1)),
        track(4, "Snare Clap", Some(1)),
        track(5, "Shaker", Some(1)),
        track(6, "Percussion 2", Some(1)),
        track(7, "Tamb", Some(6)),
        track(8, "Congas", Some(1)),
        track(9, "Close", Some(8)),
        track(10, "Overheads", Some(1)),
        track(11, "Snare", Some(1)),
        track(12, "Clap", Some(11)),
        track(13, "Claps R", Some(1)),
        track(14, "Stomps", Some(1)),
        track(15, "Sample Kit", Some(1)),
        track(16, "808 Clap", Some(15)),
        track(17, "Cajon Bottom", Some(1)),
        track(18, "Perc 1", Some(1)),
        track(19, "T1", Some(1)),
    ]);
    let made = kit::group_of_folder(editing::EditGroupId(1), presets::drums(), &tracks, TrackId(1), &|_| true);
    assert_eq!(made.tracks.iter().map(|t| t.track.0).collect::<Vec<_>>(), [2, 4, 10, 12, 16, 19]);
    let percussion = |id| kit::is_percussion(&tracks, TrackId(id));
    assert_eq!([2, 4, 10, 12, 16, 19].map(percussion), [false; 6]);
    assert_eq!([3, 5, 7, 9, 13, 14, 17, 18].map(percussion), [true; 8]);
    assert_eq!(kit::preset_of(&tracks, TrackId(6)).name, "percussion");
    assert!(!kit::is_percussion_folder("Drums and Percussion"));
}

/// A song's folder isn't a drum's for having "hat" or "tom" in its name,
/// nor is a cowbell on the kit a reason to take a shaker in.
#[test]
fn a_folders_name_makes_no_drum_of_percussion() {
    let track = |id, name: &str, parent: Option<u64>| track::Track {
        parent: parent.map(TrackId),
        ..track::Track::new(TrackId(id), name)
    };
    let tracks = Tracks::from_tracks([
        track(1, "What a Beautiful Name", None),
        track(2, "Shaker", Some(1)),
        track(3, "Custom Kit", Some(1)),
        track(4, "Kick", Some(3)),
        track(5, "Shaker", Some(3)),
        track(6, "Snare", Some(3)),
        track(7, "Clap", Some(6)),
        track(8, "Cowbell", Some(3)),
        track(9, "Tambourine", Some(3)),
    ]);
    let over = |id| kit::is_played_over(&tracks, TrackId(id));
    assert_eq!([2, 5, 9].map(over), [true; 3]);
    assert_eq!([4, 7, 8].map(over), [false; 3]);
    assert!(kit::is_percussion(&tracks, TrackId(8)));
    let made = kit::group_of_folder(editing::EditGroupId(1), presets::drums(), &tracks, TrackId(3), &|_| true);
    assert_eq!(made.tracks.iter().map(|t| t.track.0).collect::<Vec<_>>(), [4, 7, 8]);
    let new = |id: TrackId| id.0 == 9;
    assert_eq!(kit::joining(&made, &tracks, TrackId(3), &new), []);
}

#[test]
fn tracks_recorded_in_one_pass_are_one_performance() {
    let mic = |id| editing::GroupTrack::new(TrackId(id), None);
    let spans = |track: TrackId| match track.0 {
        1 => vec![(0.0, 8.0), (10.0, 12.0)],
        2 => vec![(4.0, 9.0)],
        3 => vec![(10.0, 12.004)],
        4 => vec![(4.0, 8.0)],
        _ => Vec::new(),
    };
    let parts = kit::performances(&[1, 2, 3, 4, 5].map(mic), &spans);
    let parts: Vec<Vec<u64>> = parts.iter().map(|part| part.iter().map(|t| t.track.0).collect()).collect();
    assert_eq!(parts, [vec![1, 3], vec![2], vec![4], vec![5]]);
}

#[test]
fn a_second_kit_stays_out_unless_it_is_the_same_performance() {
    let track = |id, name: &str, parent: Option<u64>| track::Track {
        parent: parent.map(TrackId),
        ..track::Track::new(TrackId(id), name)
    };
    let tracks = Tracks::from_tracks([
        track(1, "Drums", None),
        track(2, "Drum Kit", Some(1)),
        track(3, "Kick In", Some(2)),
        track(4, "Snare Top", Some(2)),
        track(5, "Electronic Kit", Some(1)),
        track(6, "Kick 808", Some(5)),
        track(7, "Sample Kit", Some(1)),
        track(8, "Kick", Some(7)),
        track(9, "Room Kit", Some(1)),
        track(10, "Snare Far", Some(9)),
        track(11, "Percussion", Some(1)),
        track(12, "Shaker", Some(11)),
        track(13, "Tambourine", Some(11)),
    ]);
    let drums = || presets::drums();
    let ids = |of: &[editing::GroupTrack]| of.iter().map(|t| t.track.0).collect::<Vec<_>>();
    let mut made = kit::group_of_folder(editing::EditGroupId(1), drums(), &tracks, TrackId(1), &|_| true);
    assert_eq!(ids(&made.tracks), [3, 4, 8, 10]);
    // A group that has percussion in it already takes more of it, and still
    // none of the other kit.
    made.tracks.push(editing::GroupTrack::new(TrackId(12), None));
    let new = |id| ![3, 4, 8, 10, 12].map(TrackId).contains(&id);
    assert_eq!(ids(&kit::joining(&made, &tracks, TrackId(1), &new)), [13]);
}

#[test]
fn hits_are_found_on_a_kits_folder_and_on_percussions_and_on_no_other() {
    let track = |id, name: &str, parent: Option<u64>| track::Track {
        parent: parent.map(TrackId),
        ..track::Track::new(TrackId(id), name)
    };
    let tracks = Tracks::from_tracks([
        track(1, "Band", None),
        track(2, "Drums", Some(1)),
        track(3, "Kick", Some(2)),
        track(4, "Kick In", Some(3)),
        track(5, "Percussion", Some(2)),
        track(6, "Shaker", Some(5)),
        track(7, "Bass", Some(1)),
        track(8, "Clean", Some(7)),
        track(9, "Loud one", None),
        track(10, "Snare Top", Some(9)),
        track(11, "Drum Kit", None),
    ]);
    assert_eq!(kit::hit_folders(&tracks), [2, 5, 9].map(TrackId));
}
