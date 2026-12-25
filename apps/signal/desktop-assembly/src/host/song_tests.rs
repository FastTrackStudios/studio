//! What goes with the song on: the rig it names, the set's place, the cue
//! program mode writes.

use setlist::EntryId;
use signal_cues::{Cue, Place, SongOverrides};
use signal_pages::SignalHost as _;
use signal_performance::{FootController as _, PerformAction};
use song_base::{Section, SongBase};
use tempo_map::{TempoMap, TimeSignature};

use super::{Desktop, Heard, remembered_rig, save_sheet, sheet_to_edit};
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

/// A song's own rig, made for it, is on: the next start opens the library's
/// rig the player was on, which that one has no place in.
#[test]
fn a_songs_own_rig_is_not_what_the_next_start_opens() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, _, bass) = both(home.path());
    let last = || remembered_rig(&desktop.home);
    assert_eq!(last().as_deref(), Some(BASS));
    let mut brought = desktop.state.borrow().tabs.get(bass).expect("its tab").copy.now();
    brought.name = "One's own".into();
    desktop.play_brought(&mut desktop.state.borrow_mut(), brought);
    until(&desktop, "the song's rig", || plays(&desktop, "One's own"));
    assert_eq!(last().as_deref(), Some(BASS), "still the library's");
}

/// A rig a song opened, then opened by the player as well: the next song's
/// goes in a tab of its own.
#[test]
fn a_songs_rig_the_player_opens_is_theirs() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, _, bass) = both(home.path());
    let mut brought = desktop.state.borrow().tabs.get(bass).expect("its tab").copy.now();
    brought.name = "Two's own".into();
    desktop.save_rig(bass).expect("saved");
    desktop.close_rig(bass);
    desktop.tick();
    let songs = desktop.state.borrow_mut().tabs.library(BASS, true);
    desktop.load_rig(BASS);
    until(&desktop, "the bass", || plays(&desktop, BASS));
    let next = desktop.state.borrow_mut().tabs.song(brought.clone());
    assert_ne!(next, songs);
    assert_eq!(desktop.open_rigs().named(BASS), Some(songs), "the player's stays");
    brought.name = "Three's own".into();
    assert_eq!(desktop.state.borrow_mut().tabs.song(brought), next, "a song's goes for the next");
}

/// A block the song sets, set in the rig too while the song is on: the rig
/// goes on with the song's value, and has its own back after the song.
#[test]
fn an_edit_under_a_song_leaves_the_songs_value_sounding() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, bench, guitar, _) = both(home.path());
    desktop.show_rig(guitar);
    set(&desktop, &["One", "Two"]);
    desktop.tick();
    let mix = |value| signal_cues::OverrideEdit::Set {
        scope: signal_cues::Scope::Song,
        block: "delay".into(),
        param: "mix".into(),
        value,
    };
    desktop.edit_song_overrides("One", &mix(0.77)).expect("set");
    let live = desktop.live();
    let was = live.document.profile().expect("its profile");
    let playing = bench.rig(GUITAR).told().playing;
    // What sounds: the chain as built, then what was set on it since.
    let heard = || {
        let told = bench.rig(GUITAR).told();
        let set = told
            .values
            .get(&(playing.clone(), "delay".into()))
            .and_then(|all| all.get("mix").copied());
        let built = told.patches.iter().find(|(id, _)| *id == playing).and_then(|(_, chain)| {
            let blocks = chain.lanes.iter().flat_map(|lane| &lane.blocks);
            blocks.clone().find(|block| block.id == "delay")?.params.get("mix").copied()
        });
        set.or(built)
    };
    assert_eq!(heard(), Some(0.77), "the song's");
    // As the page does it: the rig told, the document edited.
    let mut now = was.clone();
    now.block_mut("delay").expect("a delay").params.insert("mix".into(), 0.12);
    signal_live_view::follow::tell(&*bench.rig(GUITAR), signal_live_view::follow::changes(&was, &now, &|_, _| None)).expect("told");
    live.document.edit(&now).expect("edited");
    assert_eq!(heard(), Some(0.12));
    desktop.tick();
    assert_eq!(heard(), Some(0.77), "the song's again");
}
