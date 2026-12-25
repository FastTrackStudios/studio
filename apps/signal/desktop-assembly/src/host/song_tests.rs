//! What goes with the song on: the rig it names, the set's place, the cue
//! program mode writes.

use setlist::EntryId;
use signal_cues::{Cue, Place, SongOverrides};
use signal_pages::SignalHost as _;
use signal_performance::{FootController as _, PerformAction};
use song_base::{Section, SongBase};
use tempo_map::{TempoMap, TimeSignature};

use super::{Desktop, Heard, save_sheet, sheet_to_edit};
use crate::tests::tabs::{BASS, GUITAR, both, plays, until};

fn cue(section: &str, patch: &str) -> Cue {
    Cue {
        section: section.into(),
        patch: patch.into(),
        alternate: None,
    }
}

/// The set `titles`, on the first.
fn set(desktop: &Desktop, titles: &[&str]) {
    let mut state = desktop.state.borrow_mut();
    state.songs = (1..).map(EntryId).zip(titles.iter().map(|title| (*title).to_owned())).collect();
    state.place = Some(Place::default());
}

/// The patches told to the rig's pages since the last look, by their ids.
fn told(desktop: &Desktop) -> Vec<String> {
    let acts = desktop.pedal.take_actions();
    acts.into_iter()
        .filter_map(|act| match act {
            PerformAction::PlayPatch { stack, patch } => Some(signal_performance::patch_id(&stack.0, &patch.0)),
            _ => None,
        })
        .collect()
}

/// The set stepped from a song on the player's guitar to one that names the
/// bass, then to one that names none: back on the guitar, not left on the
/// bass. Each time the song's patch is played on the rig it came with.
#[test]
fn a_song_with_no_rig_of_its_own_is_played_on_the_players() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, guitar, bass) = both(home.path());
    desktop.save_rig(bass).expect("saved");
    desktop.show_rig(guitar);
    let last = |id| {
        let state = desktop.state.borrow();
        let profile = state.tabs.get(id).expect("its tab").copy.now();
        let stack = profile.stacks.last().expect("a stack");
        let patch = stack.patches.last().expect("a patch");
        signal_performance::patch_id(&stack.id.0, &patch.id.0)
    };
    let (on_guitar, on_bass) = (last(guitar), last(bass));
    set(&desktop, &["One", "Two", "Three"]);
    {
        let mut state = desktop.state.borrow_mut();
        let named = SongOverrides {
            profile: Some(BASS.to_owned()),
            ..SongOverrides::default()
        };
        state.sheet.overrides.insert("Two".into(), named);
        state.sheet.songs.insert("Two".into(), vec![cue("Verse", &on_bass)]);
        state.sheet.songs.insert("Three".into(), vec![cue("Verse", &on_guitar)]);
    }
    desktop.tick();
    let go_to = |song| {
        let mut state = desktop.state.borrow_mut();
        state.place = Some(Place { song, cue: 0 });
        desktop.cue(&mut state);
    };
    go_to(1);
    until(&desktop, "song two on its bass", || plays(&desktop, BASS));
    desktop.tick();
    assert_eq!(told(&desktop).last(), Some(&on_bass), "played on the bass");
    go_to(2);
    until(&desktop, "song three on the guitar", || plays(&desktop, GUITAR));
    let _ = told(&desktop);
    desktop.tick();
    assert_eq!(told(&desktop), [on_guitar], "played on the guitar, once");
}

/// A song's own values reach every patch of the rig, and are taken back by
/// the next song, with only the patch playing built again: the rest are
/// told, as reading all their captures again would hold up the pedal.
#[test]
fn a_songs_values_are_told_and_only_what_plays_is_built() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, _) = both(home.path());
    desktop.show_rig(guitar);
    let rig = bench.rig(GUITAR);
    let playing = rig.told().playing;
    let (other, block) = rig
        .told()
        .patches
        .into_iter()
        .filter(|(id, _)| *id != playing)
        .find_map(|(id, chain)| {
            let mut blocks = chain.lanes.into_iter().flat_map(|lane| lane.blocks);
            Some((id, blocks.find(|block| !block.params.is_empty())?))
        })
        .expect("another patch with a block");
    let (key, was) = block
        .params
        .iter()
        .next()
        .map(|(key, value)| (key.clone(), *value))
        .expect("a value");
    let own = was + 0.125;
    set(&desktop, &["One", "Two", "Three"]);
    desktop.tick();
    let mut overrides = SongOverrides::default();
    overrides
        .edit(&signal_cues::OverrideEdit::Set {
            scope: signal_cues::Scope::Song,
            block: block.id.clone(),
            param: key.clone(),
            value: own,
        })
        .expect("the song's");
    desktop.state.borrow_mut().sheet.overrides.insert("Two".into(), overrides);
    let value = || rig.told().values[&(other.clone(), block.id.clone())][&key];
    for (song, wanted) in [(1, own), (2, was)] {
        desktop.state.borrow_mut().place = Some(Place { song, cue: 0 });
        desktop.tick();
        assert!((value() - wanted).abs() < 1e-9, "song {song}: {}", value());
        let told = rig.told();
        let built = told.patches.iter().find(|(id, _)| *id == other).expect("the patch");
        let as_built = built.1.lanes.iter().flat_map(|lane| &lane.blocks).find(|each| each.id == block.id);
        assert_eq!(as_built.expect("the block").params[&key], was, "not built again");
    }
}

/// A delay a song takes off the tempo has the last tempo's times on the rig,
/// which no profile holds: its patch is built again.
#[test]
fn a_delay_a_song_takes_off_the_tempo_is_built_again() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, _) = both(home.path());
    desktop.show_rig(guitar);
    let rig = bench.rig(GUITAR);
    let playing = rig.told().playing;
    let synced = |id: &str| {
        let told = rig.told();
        let patch = told.patches.iter().find(|(each, _)| each == id).expect("the patch").1.clone();
        let mut blocks = patch.lanes.into_iter().flat_map(|lane| lane.blocks);
        blocks
            .find(|block| block.id == "delay")
            .map(|delay| delay.params.get("time_sync").copied())
    };
    let ids: Vec<String> = rig.told().patches.into_iter().map(|(id, _)| id).collect();
    let other = ids
        .iter()
        .find(|id| **id != playing && synced(id).is_some())
        .expect("another with a delay");
    set(&desktop, &["One", "Two"]);
    desktop.tick();
    let mut overrides = SongOverrides::default();
    overrides
        .edit(&signal_cues::OverrideEdit::Set {
            scope: signal_cues::Scope::Song,
            block: "delay".into(),
            param: "time_sync".into(),
            value: 0.0,
        })
        .expect("the song's");
    desktop.state.borrow_mut().sheet.overrides.insert("Two".into(), overrides);
    assert_ne!(synced(other), Some(Some(0.0)));
    desktop.state.borrow_mut().place = Some(Place { song: 1, cue: 0 });
    desktop.tick();
    assert_eq!(synced(other), Some(Some(0.0)));
}

/// The player went to another rig by hand during such a song: they stay.
#[test]
fn a_rig_picked_by_hand_during_a_song_is_kept() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, guitar, bass) = both(home.path());
    desktop.save_rig(guitar).expect("saved");
    set(&desktop, &["One", "Two"]);
    let named = SongOverrides {
        profile: Some(GUITAR.to_owned()),
        ..SongOverrides::default()
    };
    desktop.state.borrow_mut().sheet.overrides.insert("One".into(), named);
    until(&desktop, "song one on the guitar", || plays(&desktop, GUITAR));
    desktop.tick();
    desktop.show_rig(bass);
    desktop.tick();
    desktop.show_rig(guitar);
    desktop.show_rig(bass);
    desktop.state.borrow_mut().place = Some(Place { song: 1, cue: 0 });
    desktop.tick();
    desktop.tick();
    assert!(plays(&desktop, BASS));
}

/// The followed show goes on to a song with no cue where it starts (or none
/// at all): the set's place goes with it, not played yet.
#[test]
fn the_place_goes_with_the_followed_show_to_a_song_with_no_cues() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, ..) = both(home.path());
    set(&desktop, &["One", "Two"]);
    let mut state = desktop.state.borrow_mut();
    state.place = Some(Place { song: 0, cue: 3 });
    desktop.come_to(&mut state, EntryId(1));
    assert_eq!(state.place, Some(Place { song: 0, cue: 3 }), "the song it's in already");
    desktop.come_to(&mut state, EntryId(2));
    assert_eq!(state.place, Some(Place { song: 1, cue: 0 }));
    assert!(!state.unplayed, "no cue to play: the next step goes on");
    assert_eq!(state.following, Some((EntryId(2), true)));
}

/// A patch pressed in program mode in the second Tag, which has a cue of its
/// own: that one is changed, not the first Tag's.
#[test]
fn a_patch_programmed_in_the_second_tag_is_the_second_tags() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, ..) = both(home.path());
    set(&desktop, &["One"]);
    let mut sheet = sheet_to_edit(&desktop.home).expect("a sheet");
    sheet
        .songs
        .insert("One".into(), vec![cue("Tag", "a"), cue("Chorus", "b"), cue("Tag (2)", "c")]);
    save_sheet(&desktop.home, &sheet).expect("saved");
    let section = |name: &str, start: f64| Section {
        name: name.into(),
        colour: None,
        start,
        end: start + 8.0,
    };
    {
        let mut state = desktop.state.borrow_mut();
        state.sheet = sheet;
        let base = SongBase {
            start: 0.0,
            end: 24.0,
            sections: vec![section("Tag", 0.0), section("Chorus", 8.0), section("Tag", 16.0)],
            tempo: TempoMap::constant(120.0, TimeSignature::default()),
            reference: Vec::new(),
        };
        state.bases = vec![(EntryId(1), Some(base))];
        state.heard = Some(Heard {
            entry: EntryId(1),
            section: Some("Tag".into()),
            seconds: 18.0,
        });
    }
    desktop.program("mine").expect("programmed");
    let sheet = sheet_to_edit(&desktop.home).expect("a sheet");
    let patches: Vec<&str> = sheet.cues("One").iter().map(|cue| cue.patch.as_str()).collect();
    assert_eq!(patches, ["a", "b", "mine"]);
}

/// The show is in song one; the player picks song two, which has its own
/// rig. They stay there, on its patch.
#[test]
fn a_song_picked_by_hand_beside_the_show_plays_its_patch_on_its_rig() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, guitar, bass) = both(home.path());
    desktop.save_rig(bass).expect("saved");
    desktop.show_rig(guitar);
    set(&desktop, &["One", "Two"]);
    let mut state = desktop.state.borrow_mut();
    let named = SongOverrides {
        profile: Some(BASS.to_owned()),
        ..SongOverrides::default()
    };
    let profile = state.tabs.get(bass).expect("its tab").copy.now();
    let (stack, patch) = (&profile.stacks[0].id.0, &profile.stacks[0].patches[0].id.0);
    let on_bass = signal_performance::patch_id(stack, patch);
    state.sheet.overrides.insert("Two".into(), named);
    state.sheet.songs.insert("Two".into(), vec![cue("Verse", &on_bass)]);
    state.followed = true;
    state.heard = Some(Heard {
        entry: EntryId(1),
        section: None,
        seconds: 1.0,
    });
    state.place = Some(Place { song: 1, cue: 0 });
    for _ in 0..3 {
        desktop.lay_overrides(&mut state, false);
    }
    assert_eq!(state.tabs.rigs().active(), Some(bass));
    assert_eq!(state.place, Some(Place { song: 1, cue: 0 }));
    drop(state);
    assert_eq!(told(&desktop), [on_bass]);
}
