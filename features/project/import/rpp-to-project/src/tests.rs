use audio_item::{AudioItem, ChannelMode};
use item::Fade;
use project::{ProjectAction, ProjectState};
use track::TrackId;

use super::*;

/// The reference sessions, as committed (`reference/6985ad98f/sessions`).
const MULTITRACK: &str = include_str!("../../../../../reference/6985ad98f/sessions/multitrack-click/multitrack-click.RPP");
const DRUM_KIT: &str = include_str!("../../../../../reference/6985ad98f/sessions/drum-kit/drum-kit.RPP");
const WALTZ: &str = include_str!("../../../../../reference/6985ad98f/sessions/Waltz/Waltz.RPP");

fn read(text: &str) -> ReaperProject {
    rpp::parse_project_text(text).expect("a project")
}

/// Opening is applying the actions to an empty document.
fn opened(text: &str) -> (ProjectState, Vec<NotCarried>) {
    let opened = open(&read(text));
    let state = ProjectState::default().apply_all(&opened.actions).expect("every action applies");
    (state, opened.not_carried)
}

fn whats(notes: &[NotCarried]) -> Vec<&What> {
    notes.iter().map(|note| &note.what).collect()
}

/// A project with one track holding `item`, its lines indented as REAPER's.
fn one_item(lines: &str) -> String {
    format!(
        "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME \"T\"\n    <ITEM\n      POSITION 1\n      LENGTH 2\n{lines}\n      NAME it\n      <SOURCE WAVE\n        FILE \"Media/a.wav\"\n      >\n    >\n  >\n>\n"
    )
}

#[test]
fn a_multitrack_session_opens_as_three_tracks_of_one_audio_item_each() {
    let (state, notes) = opened(MULTITRACK);
    let names: Vec<&str> = state.tracks.all().iter().map(|track| track.name.as_str()).collect();
    assert_eq!(names, ["Click", "Bass", "Keys"]);
    assert!(state.tracks.all().iter().all(|track| track.gain == 1.0 && track.parent.is_none()));
    let items = state.items.all();
    assert_eq!(items.len(), 3);
    for (item, (track, file)) in items.iter().zip([(1, "Media/click.wav"), (2, "Media/bass.wav"), (3, "Media/keys.wav")]) {
        assert_eq!((item.track, item.position, item.length, item.offset), (TrackId(track), 0.0, 16.0, 0.0));
        assert_eq!(AudioItem::from_data(&item.data), Some(AudioItem::new(file)));
    }
    assert_eq!(
        whats(&notes),
        [
            &What::Tempo {
                bpm: 120.0,
                numerator: 4,
                denominator: 4
            },
            &What::Regions { count: 3 }
        ]
    );
}

#[test]
fn folders_nest_by_the_depth_change_and_a_track_off_its_parent_is_noted() {
    let (state, notes) = opened(DRUM_KIT);
    let parent = |name: &str, nth: usize| {
        let track = state.tracks.all().iter().filter(|track| track.name == name).nth(nth).expect(name);
        track.parent.map(|parent| state.tracks.get(parent).expect("a parent").name.clone())
    };
    assert_eq!(parent("Click", 0), None);
    assert_eq!(parent("Drums", 0), None);
    assert_eq!(parent("Kick", 0).as_deref(), Some("Drums"));
    assert_eq!(parent("In", 0).as_deref(), Some("Kick"));
    assert_eq!(parent("Trig", 0).as_deref(), Some("Kick"), "ISBUS 2 -1 is still inside");
    assert_eq!(parent("Snare", 0).as_deref(), Some("Drums"), "and closes Kick after it");
    assert_eq!(parent("Trig", 1).as_deref(), Some("Snare"));
    assert_eq!(parent("OH", 0).as_deref(), Some("Drums"));
    let off: Vec<String> = notes
        .iter()
        .filter(|note| note.what == What::NoParentSend)
        .map(|note| note.place.to_string())
        .collect();
    assert_eq!(off, ["track 6 \"Trig\"", "track 10 \"Trig\""]);
    assert_eq!(state.items.all().len(), 8);
}

/// `ISBUS 0 -1` closes a folder too, and `ISBUS 2 -2` closes two (the old
/// loader's rule, `project_loader.rs:391-402`).
#[test]
fn a_last_track_closes_as_many_folders_as_it_says() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME A\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME B\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME C\n    ISBUS 2 -2\n  >\n  <TRACK\n    NAME D\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME E\n    ISBUS 0 -1\n  >\n  <TRACK\n    NAME F\n  >\n>\n";
    assert_eq!(parents(&read(file).tracks), [None, Some(0), Some(1), None, Some(3), None]);
}

#[test]
fn an_item_keeps_its_offset_gain_fades_mute_and_channel_mode() {
    let (state, notes) = opened(&one_item(
        "      SOFFS 0.5\n      VOLPAN 0.5 0 0.5 -1\n      FADEIN 0 0.25 0 0 0 0 0\n      FADEOUT 0 0.5 0 0 0 0 0\n      MUTE 1 0\n      CHANMODE 3",
    ));
    let item = &state.items.all()[0];
    assert_eq!((item.position, item.length, item.offset, item.muted), (1.0, 2.0, 0.5, true));
    assert_eq!((item.fade_in, item.fade_out), (Fade::linear(0.25), Fade::linear(0.5)));
    let audio = AudioItem::from_data(&item.data).expect("audio");
    assert_eq!((audio.gain, audio.channels), (0.25, ChannelMode::Left), "item volume × take volume");
    assert_eq!(notes, []);
}

#[test]
fn the_waltz_second_vox_item_starts_3_6_s_into_its_media() {
    let (state, notes) = opened(WALTZ);
    let offsets: Vec<(f64, f64)> = state.items.all().iter().map(|item| (item.position, item.offset)).collect();
    assert_eq!(offsets, [(0.0, 0.0), (0.0, 0.0), (3.6, 3.6)]);
    assert_eq!(
        whats(&notes)[1..],
        [&What::Markers { count: 1 }, &What::Regions { count: 2 }]
    );
}

#[test]
fn what_an_item_holds_beyond_the_contracts_is_noted_where_it_is() {
    let (state, notes) = opened(&one_item(
        "      PLAYRATE 2 1 3 -1 0 0.0025\n      FADEIN 1 0.25 0 0 0 0 0\n      VOLPAN 8 0.5 1 -1\n      CHANMODE 1\n      LOOP 1",
    ));
    let item = &state.items.all()[0];
    assert_eq!(item.rate, 2.0, "kept: the document holds a rate");
    let place = "track 1 \"T\", item \"it\" at 1 s";
    let said: Vec<String> = notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            format!("{place}: take pan 0.5: played centred"),
            format!("{place}: gain 8: held at 4"),
            format!("{place}: channel mode ReverseStereo: played as normal"),
            format!("{place}: play rate 2: kept, but silent until stretching is built"),
            format!("{place}: pitch 3 semitones: not shifted"),
            format!("{place}: a Square fade in: faded in a straight line"),
            format!("{place}: loop source: silent past its source's end instead of repeating"),
        ]
    );
}

#[test]
fn midi_and_empty_items_are_left_out_and_said_so() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  <TRACK\n    NAME T\n    <ITEM\n      POSITION 0\n      LENGTH 1\n      <SOURCE MIDI\n        HASDATA 1 960 QN\n      >\n    >\n    <ITEM\n      POSITION 1\n      LENGTH 1\n      <SOURCE EMPTY\n      >\n    >\n    <ITEM\n      POSITION 2\n      LENGTH 0\n      <SOURCE WAVE\n        FILE \"a.wav\"\n      >\n    >\n  >\n>\n";
    let (state, notes) = opened(file);
    assert!(state.items.all().is_empty());
    assert_eq!(
        whats(&notes),
        [
            &What::Midi,
            &What::NoAudio { source: "Empty".into() },
            &What::Unplayable { length: 0.0 }
        ]
    );
}

/// REAPER plays silence where an item starts before its source; trimmed to
/// the source, it plays the same. (The old loader played the source from
/// the item's start instead: `project_loader.rs:924`. Not copied.)
#[test]
fn an_item_starting_before_its_source_is_trimmed_to_it() {
    let (state, notes) = opened(&one_item("      SOFFS -0.5"));
    let item = &state.items.all()[0];
    assert_eq!((item.position, item.length, item.offset), (1.5, 1.5, 0.0));
    assert_eq!(notes, []);
}

#[test]
fn a_track_s_mix_is_carried_and_what_the_mixer_lacks_is_noted() {
    let file = "<REAPER_PROJECT 0.1 \"7.0\" 0\n  MASTER_VOLUME 0.5 0 -1 -1 1\n  <TRACK\n    NAME Bus\n    VOLPAN 0.5 -0.25 -1 -1 1\n    MUTESOLO 1 1 0\n    IPHASE 1\n    ISBUS 1 1\n  >\n  <TRACK\n    NAME In\n    ISBUS 2 -1\n    AUXRECV 0 0 1 0 0 0 0 0 0 -1:U 0 -1 ''\n  >\n>\n";
    let (state, notes) = opened(file);
    let bus = &state.tracks.all()[0];
    assert_eq!((bus.gain, bus.pan, bus.muted, bus.soloed), (0.5, -0.25, true, true));
    assert_eq!(state.tracks.all()[1].parent, Some(TrackId(1)));
    let said: Vec<String> = notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "the master: volume 0.5, pan 0: the master plays at unity",
            "track 1 \"Bus\": a folder's volume, pan, mute or solo: reaches the folder track only, not its tracks",
            "track 1 \"Bus\": polarity inverted: played as it is",
            "track 2 \"In\": 1 receives: not routed",
        ]
    );
}

#[test]
fn opening_twice_gives_the_same_actions_and_they_name_no_file_format() {
    let first = open(&read(DRUM_KIT));
    assert_eq!(first, open(&read(DRUM_KIT)));
    assert!(first.actions.iter().all(|action| matches!(action, ProjectAction::Track(_) | ProjectAction::Item(_))));
    let json = serde_json::to_value(&first.not_carried).expect("JSON");
    assert_eq!(json[0]["place"]["place"], "project");
    assert_eq!(json[0]["what"]["what"], "tempo");
}
