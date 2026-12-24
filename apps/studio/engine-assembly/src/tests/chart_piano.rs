//! The song's chart on a piano, offline: nothing at all while it's off, then
//! exactly the song and the piano together, at its own level and with its own
//! mute, and never anything in the project.

use super::instruments::{RATE, Sine, by_hand, engine_with, left, play};
use crate::ChartPiano;
use chart_playback::Plays;

use item::{ItemAction, ItemId};
use midi::MidiEvent;
use midi_conventions::Role;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project as _;
use track::{Track, TrackAction, TrackId};

const FRAMES: u64 = 96_000;

/// A song of a synth's two notes and a chart: a C chord for a beat at 120 on
/// beat 1 (24,000 to 48,000), on a track of its own.
fn song() -> crate::Engine {
    let engine = engine_with("fts:synth", None);
    let mut chart = MidiItem::new();
    for (id, pitch) in (1..).zip([60, 64, 67]) {
        chart.notes.insert(NoteId(id), Note::new(Q, Q, pitch, 100));
    }
    let mut item = chart.item(ItemId(7), TrackId(7), 0.0, 2.0);
    Role::Chart.write_into(&mut item.data);
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(7), "CHORD"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    engine
}

fn rendered(engine: &crate::Engine) -> Vec<f32> {
    play(engine);
    left(engine.render_wav(FRAMES).unwrap())
}

/// The chart's notes as the piano plays them, on their frames.
fn struck(engine: &crate::Engine) -> Vec<(u64, MidiEvent)> {
    let state = engine.project.state();
    let notes = MidiItem::of(state.items.get(ItemId(7)).unwrap()).unwrap();
    let voiced = chart_playback::voiced(&notes, Plays::All);
    let notes: Vec<Note> = voiced.notes.values().copied().collect();
    let ons = notes
        .iter()
        .map(|note| (24_000, MidiEvent::note_on(0, 0, note.pitch, note.velocity)));
    let offs = notes.iter().map(|note| (48_000, MidiEvent::note_off(0, 0, note.pitch)));
    ons.chain(offs).collect()
}

fn furthest(a: &[f32], b: impl Iterator<Item = f32>) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

#[test]
fn a_song_sounds_the_same_until_its_chart_is_played_then_the_piano_is_added_to_it() {
    let sine = Sine::new();
    let bare = rendered(&engine_with("fts:synth", None));
    let engine = song();
    let before = engine.project.state();
    assert_eq!(engine.chart_piano(), None);
    assert_eq!(rendered(&engine), bare, "a chart alone changes no sample");

    let struck = struck(&engine);
    let alone = by_hand(&mut *sine.sampler(), &struck, FRAMES);
    assert!(alone.iter().any(|sample| sample.abs() > 0.01), "the piano by hand sounds");
    let piano = ChartPiano::new(sine.spec.display().to_string());
    for gain in [1.0, 0.5] {
        // A song of its own each time: a synth's oscillators run on.
        let engine = song();
        engine.play_chart(Some(ChartPiano { gain, ..piano.clone() }));
        let both = bare.iter().zip(&alone).map(|(song, piano)| song + piano * gain as f32);
        // Under -90 dBFS: the sums are made in another order.
        let off = furthest(&rendered(&engine), both);
        assert!(off < 3e-5, "at {gain}: {off} from the song and the piano together");
        assert_eq!(engine.project.state(), before, "nothing of it is in the project");
    }

    let muted = song();
    muted.play_chart(Some(ChartPiano {
        muted: true,
        ..piano.clone()
    }));
    assert_eq!(rendered(&muted), bare, "muted, it's the song alone");
    let off = song();
    off.play_chart(Some(piano));
    off.play_chart(None);
    assert_eq!(rendered(&off), bare, "off again, it's the song alone");
}

#[test]
fn hearing_the_references_alone_leaves_the_piano_out_and_the_mix_has_it_again() {
    let sine = Sine::new();
    let engine = song();
    let state = engine.project.state();
    engine.play_chart(Some(ChartPiano::new(sine.spec.display().to_string())));
    let heard = || engine.mix.lock().unwrap().heard.clone().and_then(|(_, heard)| heard);
    let pianos = |heard: Option<std::sync::Arc<project::ProjectState>>| {
        let piano = chart_playback::piano_track(&state);
        heard.is_some_and(|heard| heard.tracks.get(piano).is_some())
    };
    assert!(pianos(heard()), "the mix, with its piano");
    engine.mix.lock().unwrap().hear(setlist::Hearing::Reference, &state);
    assert!(!pianos(heard()), "the references alone");
    engine.mix.lock().unwrap().hear(setlist::Hearing::Stems, &state);
    assert!(pianos(heard()), "the mix again");
    // Compared with a reference that has gone: the mix, with its piano.
    let compared = reference_compare::Compared {
        on: true,
        ..reference_compare::Compared::default()
    };
    engine.mix.lock().unwrap().compare(compared, &state);
    assert!(pianos(heard()), "no reference to compare with");
}
