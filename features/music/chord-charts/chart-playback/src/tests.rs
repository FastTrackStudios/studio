use item::{Item, ItemAction, ItemId};
use midi_conventions::Role;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::MixerAction;
use project::ProjectState;
use track::{Track, TrackAction, TrackId};

use super::{ChartPiano, Plays, piano_track, with_piano};

/// A C chord for a bar and a tune's note over it, on `track`, from 2 seconds.
fn chart(track: u64) -> Item {
    let mut notes = MidiItem::new();
    for (id, pitch) in (1..).zip([60, 64, 67]) {
        notes.notes.insert(NoteId(id), Note::new(0, 4 * Q, pitch, 80));
    }
    let tune = Note {
        channel: chart_midi::MELODY_CHANNEL,
        ..Note::new(Q, Q, 76, 80)
    };
    notes.notes.insert(NoteId(9), tune);
    let mut item = notes.item(ItemId(5), TrackId(track), 2.0, 2.0);
    Role::Chart.write_into(&mut item.data);
    item
}

fn song(chart: Option<Item>) -> ProjectState {
    let mut actions = vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(1), "Drums"),
        }
        .into(),
        TrackAction::AddTrack {
            track: Track::new(TrackId(2), "Chords"),
        }
        .into(),
    ];
    actions.extend(chart.map(|item| ItemAction::AddItem { item }.into()));
    ProjectState::default().apply_all(&actions).unwrap()
}

fn pitches(heard: &ProjectState, track: TrackId) -> Vec<u8> {
    let item = heard.items.on(track).next().expect("the piano's item");
    let mut pitches: Vec<u8> = MidiItem::of(item).unwrap().notes.values().map(|note| note.pitch).collect();
    pitches.sort_unstable();
    pitches
}

#[test]
fn the_chart_is_one_more_track_with_its_own_level_and_mute() {
    let song = song(Some(chart(2)));
    let piano = ChartPiano {
        gain: 0.5,
        muted: true,
        ..ChartPiano::new("Grand.signalpack")
    };
    let heard = with_piano(&song, &piano).expect("a chart to play");
    let track = piano_track(&song);
    assert_eq!(heard.tracks.all().len(), 3);
    assert_eq!(heard.tracks.get(track).unwrap().name, "Piano");
    let strip = heard.mixer.strip(track);
    assert_eq!((strip.gain, strip.muted, strip.solo_safe), (0.5, true, true));
    let item = heard.items.on(track).next().unwrap();
    assert_eq!((item.position, item.length), (2.0, 2.0), "where the chart is");
    assert_eq!(Role::of(&item.data), None, "the song still has one chart");
    let chain = heard.effects.chain(effect_chains::Owner::Track(track)).expect("its instrument");
    assert!(format!("{chain:?}").contains("Grand.signalpack"));
    // The song's own tracks and items as they were.
    assert_eq!(heard.tracks.all()[..2], song.tracks.all()[..]);
    assert_eq!(heard.items.get(ItemId(5)), song.items.get(ItemId(5)));
    assert_eq!(heard.mixer.strip(TrackId(1)), song.mixer.strip(TrackId(1)));
}

#[test]
fn the_chords_or_the_melody_alone() {
    let song = song(Some(chart(2)));
    let of = |plays| {
        let piano = ChartPiano {
            plays,
            ..ChartPiano::new("Grand.signalpack")
        };
        pitches(&with_piano(&song, &piano).unwrap(), piano_track(&song))
    };
    assert_eq!(of(Plays::Melody), [76]);
    let chords = of(Plays::Chords);
    assert_eq!(
        chords.iter().map(|pitch| pitch % 12).filter(|class| *class == 0).count(),
        2,
        "a bass and a voicing: {chords:?}"
    );
    let mut all = chords;
    all.push(76);
    all.sort_unstable();
    assert_eq!(of(Plays::All), all);
}

#[test]
fn a_song_without_a_chart_is_heard_as_it_is() {
    let piano = ChartPiano::new("Grand.signalpack");
    assert_eq!(with_piano(&song(None), &piano), None);
    let mut empty = chart(2);
    empty.data = MidiItem::new().write_into(&midi_item::MidiItem::new().item(ItemId(5), TrackId(2), 0.0, 1.0).data);
    Role::Chart.write_into(&mut empty.data);
    assert_eq!(with_piano(&song(Some(empty)), &piano), None, "nothing in it to play");
}

#[test]
fn a_piano_with_a_keyboard_is_there_with_nothing_written() {
    let keyboard = ChartPiano {
        keyboard: true,
        ..ChartPiano::new("piano.signalpack")
    };
    let bare = ProjectState::default();
    let heard = with_piano(&bare, &keyboard).expect("the piano");
    assert!(heard.mixer.strip(piano_track(&bare)).armed);
    assert_eq!(heard.items.all().len(), 0);
}

#[test]
fn it_plays_with_the_notation_muted_and_beside_a_track_with_its_id() {
    let taken = piano_track(&song(None));
    let mut song = song(Some(Item { muted: true, ..chart(2) }));
    song = song
        .apply(
            &TrackAction::AddTrack {
                track: Track::new(taken, "Mine"),
            }
            .into(),
        )
        .unwrap();
    song = song
        .apply(
            &MixerAction::SetMute {
                id: TrackId(2).into(),
                muted: true,
            }
            .into(),
        )
        .unwrap();
    let heard = with_piano(&song, &ChartPiano::new("Grand.signalpack")).unwrap();
    let track = piano_track(&song);
    assert_ne!(track, taken);
    assert!(!heard.items.on(track).next().unwrap().muted);
    assert_eq!(heard.tracks.get(taken).unwrap().name, "Mine");
}
