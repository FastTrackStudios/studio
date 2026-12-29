//! What is behind a macro, one control at a time.

use super::*;
use crate::Detail;

fn details(sets: &Sets, song: &Song, track: &str, name: &str) -> Vec<Detail> {
    sets.details(&song.project, song.owner(track), &song.cell(sets, track, name))
}

fn ids(details: &[Detail]) -> Vec<String> {
    details.iter().map(Detail::id).collect()
}

#[test]
fn punchs_are_what_it_sweeps_and_then_the_rest_of_the_compressor() {
    let sets = sets();
    let song = song().track("Kick").effect("comp", &[("threshold", -20.0), ("ratio", 6.0)]);
    let details = details(&sets, &song, "Kick", "Punch");
    let threshold = &details[0];
    assert_eq!((threshold.id().as_str(), threshold.now), ("threshold", -20.0));
    assert_eq!(threshold.swept, Some([0.0, -32.0]));
    let at = threshold.swept_at().expect("it is swept");
    assert!(close(at[0], 1.0) && close(at[1], 28.0 / 60.0), "{at:?}");
    assert!(close(threshold.at(), 40.0 / 60.0));
    assert_eq!(threshold.text(), "-20.0 dB");
    // Each once, the ones it leaves alone last, and all the first controls.
    let swept = details.iter().map(|detail| detail.swept.is_some());
    assert!(swept.is_sorted_by(|a, b| a >= b), "{:?}", ids(&details));
    let all = ids(&details);
    let each: BTreeSet<&String> = all.iter().collect();
    assert_eq!(each.len(), all.len(), "{all:?}");
    assert!(sets.first_of("comp").iter().all(|id| each.contains(id)), "{all:?}");
    let ratio = details.iter().find(|detail| detail.id() == "ratio").expect("there");
    assert_eq!((ratio.now, ratio.swept), (6.0, None));
}

/// Set by hand between two turns, the macro goes on from there.
#[test]
fn after_one_is_set_by_hand_the_macro_doesnt_jump() {
    let sets = sets();
    let mut song = song().track("Kick").effect("comp", &[("threshold", -20.0)]);
    song.turn(&sets, "Kick", "Punch", 0.7);
    let threshold = details(&sets, &song, "Kick", "Punch").remove(0);
    song.apply(&[threshold.set_to(-10.0).expect("it can be set")]);
    assert_eq!(song.value("1", "threshold"), Some(-10.0));
    assert_eq!(song.cell(&sets, "Kick", "Punch").knob.value.get(), 0.7, "the knob stays");
    song.turn(&sets, "Kick", "Punch", 0.7001);
    let now = song.value("1", "threshold").expect("written");
    assert!(now < -10.0 && now > -10.05, "{now}");
    // By its place on its own knob: the middle of 0 to -60 dB.
    let threshold = details(&sets, &song, "Kick", "Punch").remove(0);
    song.apply(&[threshold.set(0.5).expect("it can be set")]);
    assert_eq!(song.value("1", "threshold"), Some(-30.0));
}

/// Its band's gain first, and the band's other controls; not the switches it
/// puts the band in with.
#[test]
fn a_regions_are_its_bands() {
    let sets = sets();
    let mut song = song().track("Kick").effect("eq", &[]);
    song.turn(&sets, "Kick", "Weight", 0.75);
    let band = song
        .cell(&sets, "Kick", "Weight")
        .shown
        .and_then(|shown| shown.band)
        .expect("its band");
    let all = ids(&details(&sets, &song, "Kick", "Weight"));
    assert_eq!(all[0], eq::band_id("gain", band));
    let each: BTreeSet<&String> = all.iter().collect();
    assert_eq!(each.len(), all.len(), "{all:?}");
    for id in ["freq", "q"] {
        assert!(each.contains(&eq::band_id(id, band)), "{all:?}");
    }
    assert!(!each.contains(&eq::band_id("on", band)), "{all:?}");
    assert!(all.iter().all(|id| id.ends_with(&format!("_{}", band + 1))), "{all:?}");
}

#[test]
fn there_are_none_while_the_effect_isnt_there() {
    let sets = sets();
    let song = song().track("Kick");
    assert!(details(&sets, &song, "Kick", "Punch").is_empty());
}

/// A folder's reach into its tracks: each control is its own track's.
#[test]
fn one_on_another_track_is_set_there() {
    let sets = sets();
    let mut song = song()
        .folder("Kick")
        .track("Kick In")
        .effect("comp", &[("threshold", -20.0)])
        .track("Kick Squash")
        .effect("comp", &[])
        .called("Squash");
    let punch = details(&sets, &song, "Kick", "Punch").remove(0);
    assert_eq!((punch.owner, punch.block.as_str()), (song.owner("Kick In"), "1"));
    song.apply(&[punch.set_to(-15.0).expect("it can be set")]);
    assert_eq!(song.value("1", "threshold"), Some(-15.0));
    let fader = details(&sets, &song, "Kick", "Thick").remove(0);
    assert_eq!(
        (fader.owner, fader.id().as_str(), fader.now),
        (song.owner("Kick Squash"), strip::VOLUME, 1.0)
    );
    song.apply(&[fader.set_to(0.25).expect("it can be set")]);
    assert_eq!(song.project.mixer.strip(TrackId(3)).gain, 0.25);
}

/// Nothing is heard of a band that is off: there is nothing to turn yet.
#[test]
fn one_that_isnt_on_yet_has_none() {
    let sets = sets();
    let mut song = song().track("Kick").effect("eq", &[]);
    assert!(song.cell(&sets, "Kick", "Weight").is_waiting());
    assert!(details(&sets, &song, "Kick", "Weight").is_empty());
    song.turn(&sets, "Kick", "Weight", 0.7);
    assert!(!song.cell(&sets, "Kick", "Weight").is_waiting());
    assert!(!details(&sets, &song, "Kick", "Weight").is_empty());
}
