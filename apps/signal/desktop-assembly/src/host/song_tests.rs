//! What goes with the song on: the rig it names, the set's place, the cue
//! program mode writes.

use setlist::EntryId;
use signal_cues::{Cue, Place, SongOverrides};
use signal_pages::SignalHost as _;
use signal_performance::{FootController as _, PerformAction};
use song_base::{Section, SongBase};
use tempo_map::{TempoMap, TimeSignature};

use super::{BaseRead, Desktop, Heard, LOOKS_AT_SESSION, leaves, remembered_rig, save_sheet, sheet_to_edit};
use crate::tests::own_song::Kept;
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

/// A delay a song puts on the tempo, or takes off it, has other times on the
/// rig than any profile holds: its patch is built again.
#[test]
fn a_delay_a_song_puts_on_the_tempo_is_built_again() {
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
        .find(|id| **id != playing && synced(id) == Some(Some(0.0)))
        .expect("another with a delay in milliseconds");
    set(&desktop, &["One", "Two"]);
    desktop.tick();
    let mut overrides = SongOverrides::default();
    overrides
        .edit(&signal_cues::OverrideEdit::Set {
            scope: signal_cues::Scope::Song,
            block: "delay".into(),
            param: "time_sync".into(),
            value: 1.0,
        })
        .expect("the song's");
    desktop.state.borrow_mut().sheet.overrides.insert("Two".into(), overrides);
    assert_eq!(synced(other), Some(Some(0.0)));
    desktop.state.borrow_mut().place = Some(Place { song: 1, cue: 0 });
    desktop.tick();
    assert_eq!(synced(other), Some(Some(1.0)));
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
        let read = BaseRead {
            base: Some(base),
            written: None,
            looked: std::time::Instant::now(),
        };
        state.bases = vec![(EntryId(1), read)];
        state.heard = Some(Heard {
            entry: EntryId(1),
            section: Some(("Tag".into(), 1)),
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

/// A show with no copy of its songs here says its sections: the second
/// Chorus is its own, and between two sections the patch on stays.
#[test]
fn the_shows_word_places_the_song_and_none_moves_nothing() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, ..) = both(home.path());
    set(&desktop, &["One"]);
    let mut state = desktop.state.borrow_mut();
    let profile = desktop.profile_on(&state);
    let patches: Vec<String> = profile
        .stacks
        .iter()
        .flat_map(|stack| {
            stack
                .patches
                .iter()
                .map(|patch| signal_performance::patch_id(&stack.id.0, &patch.id.0))
        })
        .take(2)
        .collect();
    let (one, two) = (&patches[0], &patches[1]);
    let cues = vec![cue("Intro", one), cue("Chorus", one), cue("Chorus (2)", two)];
    state.sheet.songs.insert("One".into(), cues);
    let mut go = |seconds: f64, said: Option<(&str, u32)>, come: bool| {
        let said = said.map(|(name, nth)| (name.to_owned(), nth));
        desktop.follow_auto(&mut state, EntryId(1), seconds, true, said, seconds * 1e3, come);
        state.place.expect("a place").cue
    };
    assert_eq!(go(0.0, None, true), 0, "come, nothing said: the first");
    assert_eq!(go(20.0, Some(("Chorus", 1)), false), 1);
    assert_eq!(go(60.0, Some(("Chorus", 2)), false), 2);
    desktop.pedal.take_programmed();
    assert_eq!(go(80.0, None, false), 2, "after the last section");
    assert!(desktop.pedal.take_programmed().is_empty());
}

/// A song with no tempo after one that had its own: the rig is given its own
/// tempo back, on every patch, and one never given a song's is left alone.
#[test]
fn a_song_with_no_tempo_is_played_at_the_rigs_own() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, _bench, guitar, _) = both(home.path());
    desktop.show_rig(guitar);
    set(&desktop, &["One", "Two"]);
    let applied = || {
        let state = desktop.state.borrow();
        state
            .tabs
            .get(guitar)
            .expect("its tab")
            .tempo_applied
            .clone()
            .map(|(_, tempo)| tempo)
    };
    let go_to = |song| {
        desktop.state.borrow_mut().place = Some(Place { song, cue: 0 });
        desktop.tick();
    };
    go_to(1);
    assert_eq!(applied(), None, "no song's tempo yet");
    let base = SongBase {
        start: 0.0,
        end: 24.0,
        sections: Vec::new(),
        tempo: TempoMap::constant(84.0, TimeSignature::default()),
        reference: Vec::new(),
    };
    let read = BaseRead {
        base: Some(base),
        written: None,
        looked: std::time::Instant::now(),
    };
    let own = {
        let mut state = desktop.state.borrow_mut();
        state.bases = vec![(EntryId(1), read)];
        let own = state.tabs.get(guitar).expect("its tab").copy.now().tempo_bpm;
        (own * 10.0).round() as i64
    };
    assert_ne!(own, 840);
    go_to(0);
    assert_eq!(applied(), Some(840));
    go_to(1);
    assert_eq!(applied(), Some(own));
}

/// The profile's first two patches, by their rig ids.
fn two_patches(desktop: &Desktop) -> (String, String) {
    let profile = desktop.profile_on(&desktop.state.borrow());
    let mut ids = profile.stacks.iter().flat_map(|stack| {
        stack
            .patches
            .iter()
            .map(|patch| signal_performance::patch_id(&stack.id.0, &patch.id.0))
    });
    (ids.next().expect("a patch"), ids.next().expect("another"))
}

/// Stepped on to the next song while the last one plays out here: its next
/// section doesn't take the player off the patch they stepped to.
#[test]
fn a_song_playing_out_doesnt_take_the_next_ones_patch_away() {
    let home = tempfile::tempdir().expect("a folder");
    let (mut desktop, ..) = both(home.path());
    let kept = Kept::default();
    desktop.song = Some(Box::new(kept.clone()));
    set(&desktop, &["One", "Two"]);
    let (one, two) = two_patches(&desktop);
    let section = |name: &str, start: f64| Section {
        name: name.into(),
        colour: None,
        start,
        end: start + 8.0,
    };
    let read = BaseRead {
        base: Some(SongBase {
            start: 0.0,
            end: 16.0,
            sections: vec![section("Chorus", 0.0), section("Outro", 8.0)],
            tempo: TempoMap::constant(120.0, TimeSignature::default()),
            reference: Vec::new(),
        }),
        written: None,
        looked: std::time::Instant::now(),
    };
    {
        let mut state = desktop.state.borrow_mut();
        state.bases = vec![(EntryId(1), read)];
        state
            .sheet
            .songs
            .insert("One".into(), vec![cue("Chorus", &one), cue("Outro", &two)]);
        state.sheet.songs.insert("Two".into(), vec![cue("Intro", &one)]);
    }
    kept.plays(EntryId(1), 7.5);
    desktop.tick();
    let next = Some(Place { song: 1, cue: 0 });
    desktop.state.borrow_mut().place = next;
    desktop.pedal.take_programmed();
    kept.plays(EntryId(1), 8.2);
    desktop.tick();
    assert!(desktop.pedal.take_programmed().is_empty(), "the outro's isn't played");
    assert_eq!(desktop.state.borrow().place, next);
}

/// A song tapped, then played: the rig in its session is brought as it
/// plays, though the set was on the song already. One picked by hand
/// after that stays.
#[test]
fn a_song_the_set_is_on_brings_its_sessions_rig_once_it_plays() {
    let home = tempfile::tempdir().expect("a folder");
    let (mut desktop, _bench, guitar, bass) = both(home.path());
    let kept = Kept::default();
    desktop.song = Some(Box::new(kept.clone()));
    let folder = home.path().join("One");
    std::fs::create_dir_all(&folder).expect("a folder");
    let mut profile = desktop.state.borrow().tabs.get(guitar).expect("its tab").copy.now();
    profile.name = "The song's own".into();
    let held = serde_json::to_string(&profile).expect("its text");
    std::fs::write(
        folder.join("One.session"),
        format!("fx kind {{signal \"signal\"}} state {held:?}\n"),
    )
    .expect("written");
    set(&desktop, &["One", "Two"]);
    {
        let mut state = desktop.state.borrow_mut();
        state.folders = vec![(EntryId(1), Some(folder.display().to_string()))];
        desktop.cue(&mut state);
    }
    desktop.tick();
    assert!(plays(&desktop, BASS), "only tapped");
    kept.plays(EntryId(1), 0.0);
    until(&desktop, "the song's own rig", || plays(&desktop, "The song's own"));
    desktop.show_rig(bass);
    for _ in 0..3 {
        desktop.tick();
    }
    assert!(plays(&desktop, BASS), "picked by hand");
}

/// The link gone: the show's last song is followed until the player goes to
/// another, which is theirs until the show is heard again.
#[test]
fn a_player_stepping_on_after_the_link_went_is_left_alone() {
    assert!(!leaves(false, true, Some(1), Some(1)), "on the show's song");
    assert!(leaves(false, true, Some(2), Some(1)));
    assert!(leaves(true, true, Some(1), Some(1)), "and back on it");
    assert!(!leaves(true, false, Some(2), Some(1)), "heard again");
    assert!(!leaves(false, true, None, Some(1)), "no set of their own");
}

/// The song's session saved again while the set is on is read again; one
/// half written leaves what was read.
#[test]
fn a_songs_session_is_read_again_once_its_saved() {
    let home = tempfile::tempdir().expect("a folder");
    let (desktop, ..) = both(home.path());
    let folder = home.path().join("One");
    let file = folder.join("One.session");
    std::fs::create_dir_all(&folder).expect("a folder");
    let mut state = desktop.state.borrow_mut();
    state.folders = vec![(EntryId(1), Some(folder.display().to_string()))];
    let mut at = std::time::SystemTime::now();
    let mut save = |text: &str| {
        at += std::time::Duration::from_secs(10);
        std::fs::write(&file, text).expect("written");
        let opened = std::fs::File::options().write(true).open(&file).expect("there");
        opened.set_modified(at).expect("dated");
    };
    let whole = session_text::to_text(&project::ProjectState::default());
    save("(");
    assert!(Desktop::base(&mut state, EntryId(1)).is_none());
    save(&whole);
    let later = |state: &mut super::State| {
        for (_, read) in &mut state.bases {
            read.looked = read.looked.checked_sub(LOOKS_AT_SESSION).expect("a while ago");
        }
    };
    later(&mut state);
    assert!(Desktop::base(&mut state, EntryId(1)).is_some(), "read again");
    save("(");
    later(&mut state);
    assert!(Desktop::base(&mut state, EntryId(1)).is_some(), "as it was");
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
