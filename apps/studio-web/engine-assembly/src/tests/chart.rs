//! MIDI on a sampled instrument, and the song's chart on a piano beside its
//! own tracks: as the desktop engine plays them. Skipped where the piano
//! isn't installed.

use std::path::{Path, PathBuf};

use super::null::{desktop_with, files, web_with};
use super::session;
use crate::{Command, WebEngine};
use chart_playback::{ChartPiano, with_piano};
use item::{ItemAction, ItemId};
use midi_conventions::Role;
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};
use transport::TransportAction;

/// The Salamander Grand, where Keyflow looks for it (`KEYFLOW_PIANO`, else
/// the content folder, Linux's or a Mac's).
fn piano() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    let content = |data: &str| home.join(data).join("FastTrackStudio/content/Salamander Grand.signalpack");
    let places = match std::env::var_os("KEYFLOW_PIANO") {
        Some(named) => vec![named.into()],
        None => vec![content(".local/share"), content("Library/Application Support")],
    };
    let found = places.iter().find(|place| place.is_file()).cloned();
    if found.is_none() {
        eprintln!("skipped: no piano at {places:?}");
    }
    found
}

/// Two chords and a tune over the second, from half a second in.
fn chart() -> MidiItem {
    let mut chart = MidiItem::new();
    let chords = [(0, [48, 60, 64, 67]), (2, [53, 57, 60, 65])];
    let notes = chords.iter().flat_map(|(beat, chord)| chord.map(|pitch| (*beat, pitch)));
    for (id, (beat, pitch)) in (1..).zip(notes) {
        chart.notes.insert(NoteId(id), Note::new(Q * beat, 2 * Q, pitch, 90));
    }
    chart
}

/// The chart on a track of its own.
fn with_chart() -> Vec<ProjectAction> {
    let mut item = chart().item(ItemId(700), TrackId(700), 0.5, 2.0);
    Role::Chart.write_into(&mut item.data);
    vec![
        TrackAction::AddTrack {
            track: Track::new(TrackId(700), "CHORD"),
        }
        .into(),
        ItemAction::AddItem { item }.into(),
    ]
}

fn furthest(one: &[f32], other: &[f32]) -> f32 {
    assert_eq!(one.len(), other.len());
    one.iter().zip(other).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

/// The web's samples of an instrument are kept in 16 bits: each voice within
/// -96 dBFS of the desktop's, eight of them sounding here.
const SIXTEEN_BITS: f32 = 8.0 / 65_536.0;

#[test]
fn a_chart_s_piano_beside_the_songs_tracks_is_the_desktop_s() {
    let Some(pack) = piano() else { return };
    let bytes = std::fs::read(&pack).expect("the pack");
    let chart = ChartPiano {
        gain: 0.7,
        ..ChartPiano::new(pack.display().to_string())
    };
    let folder = tempfile::tempdir().unwrap();
    let (project, reference) = desktop_with(folder.path(), with_chart(), Some(chart.clone()));
    let play = |chart: Option<ChartPiano>, project: &ProjectState, whole: bool| {
        let song = chart.as_ref().and_then(|chart| with_piano(project, chart));
        let song = song.as_ref().unwrap_or(project);
        web_with(folder.path(), song, 4, |engine| {
            if let Some(chart) = &chart {
                assert_eq!(engine.instruments_wanted().into_iter().collect::<Vec<_>>(), [&chart.instrument]);
                if whole {
                    engine.instruments.install_whole(&chart.instrument);
                } else {
                    engine.install_instrument(&chart.instrument, bytes.clone()).unwrap();
                }
                assert!(engine.instruments_wanted().is_empty());
            }
        })
        .0
    };
    let heard = play(Some(chart.clone()), &project, false);
    let alone = play(None, &project, false);
    assert!(furthest(&heard, &alone) > 0.02, "the piano sounds");
    // With the samples the desktop holds, what the desktop plays.
    let off = furthest(&play(Some(chart.clone()), &project, true), &reference);
    assert!(off < 1e-6, "{:.1} dBFS from the desktop's", 20.0 * off.log10());
    let rounded = furthest(&heard, &reference);
    assert!(rounded < SIXTEEN_BITS, "{:.1} dBFS from the desktop's", 20.0 * rounded.log10());

    // Muted, or never asked for: the song, sample for sample.
    let muted = ChartPiano { muted: true, ..chart };
    assert_eq!(furthest(&play(Some(muted), &project, false), &alone), 0.0);
}

#[test]
fn an_instrument_holds_only_what_its_notes_play_and_new_notes_are_added() {
    let Some(pack) = piano() else { return };
    let mut engine = WebEngine::new(session::RATE).unwrap();
    let mut project = ProjectState::default().apply_all(&with_chart()).unwrap();
    let heard = |song: &ProjectState| with_piano(song, &ChartPiano::new("piano.signalpack")).expect("it has a chart");
    engine.load(heard(&project)).unwrap();
    engine
        .install_instrument("piano.signalpack", std::fs::read(&pack).expect("the pack"))
        .unwrap();
    let held = engine.instruments.bytes();
    assert!((1..60 << 20).contains(&held), "{held} bytes");
    let mix = MixerAction::SetVolume {
        id: TrackId(700).into(),
        gain: 0.5,
    };
    engine.command(Command::Project(mix.into())).unwrap();
    assert_eq!(engine.instruments.bytes(), held, "a fader decodes nothing");

    let mut more = chart();
    more.notes.insert(NoteId(99), Note::new(0, Q, 90, 100));
    let mut item = more.item(ItemId(701), TrackId(700), 0.5, 2.0);
    Role::Chart.write_into(&mut item.data);
    project = project
        .apply_all(&[
            ItemAction::RemoveItem { id: ItemId(700) }.into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    engine.load(heard(&project)).unwrap();
    assert!(engine.instruments.bytes() > held, "the new note's sample is in");
}

#[test]
fn a_note_is_struck_for_a_moment_on_the_piano_and_none_while_it_plays() {
    let Some(pack) = piano() else { return };
    let mut engine = WebEngine::new(session::RATE).unwrap();
    let piano = ChartPiano {
        keyboard: true,
        ..ChartPiano::new("piano.signalpack")
    };
    engine
        .load(with_piano(&ProjectState::default(), &piano).expect("a keyboard"))
        .unwrap();
    engine
        .install_instrument("piano.signalpack", std::fs::read(&pack).expect("the pack"))
        .unwrap();
    let loud = |engine: &mut WebEngine, seconds: f64| {
        let sound = engine.render_interleaved((seconds * f64::from(session::RATE)) as u64, 128);
        sound.iter().fold(0.0f32, |most, sample| most.max(sample.abs()))
    };
    assert_eq!(loud(&mut engine, 0.5), 0.0);
    engine.command(Command::Strike(vec![60, 64, 67])).unwrap();
    assert!(loud(&mut engine, 0.4) > 0.02, "struck, it sounds");
    loud(&mut engine, 3.0);
    assert!(loud(&mut engine, 0.2) < 1e-3, "let go, it died away");
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    loud(&mut engine, 0.1);
    engine.command(Command::Strike(vec![60])).unwrap();
    assert!(loud(&mut engine, 0.4) < 1e-3, "nothing while the song plays");
}

#[test]
fn the_click_counts_the_song_in_and_stops() {
    let mut engine = WebEngine::new(session::RATE).unwrap();
    engine.load(ProjectState::default()).unwrap();
    engine.command(Command::CountIn(Some((0.0, 2.0)))).unwrap();
    engine
        .command(Command::Transport(TransportAction::SetMetronome { on: true }))
        .unwrap();
    engine.command(Command::Transport(TransportAction::Play)).unwrap();
    let mut loud = |frames: u64| {
        let sound = engine.render_interleaved(frames, 128);
        sound.iter().fold(0.0f32, |most, sample| most.max(sample.abs()))
    };
    assert!(loud(2 * u64::from(session::RATE) - 128) > 0.05, "it counts in");
    loud(4_800);
    assert!(loud(2 * u64::from(session::RATE)) < 1e-4, "and stops for bar one");
}

#[test]
fn what_is_not_a_pack_is_refused_and_the_song_plays_on() {
    let folder = tempfile::tempdir().unwrap();
    let (project, reference) = desktop_with(folder.path(), Vec::new(), None);
    assert_eq!(files(Path::new(folder.path())).len(), 4);
    let (heard, _) = web_with(folder.path(), &project, 4, |engine| {
        assert!(engine.install_instrument("piano", b"not a pack".to_vec()).is_err());
    });
    assert!(furthest(&heard, &reference) < 1e-6);
}
