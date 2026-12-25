//! The notes a chart sounds, against the chords written: first the MIDI the
//! piano is handed, then the pitches measured in the sound that comes out, at
//! the rates a browser or a sound card runs at. (Until 2026-12-24 the tests
//! only heard that something sounded, while middle C sounded a C#.)

use chart_playback::piano_track;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::playback::{Heard, heard};
use midi_item::MidiItem;
use studio_web_engine::{Command, WebEngine};
use transport::TransportAction;

use super::super::playback::{PIANO, Telling};

/// The frames an AudioWorklet renders at a time.
const QUANTUM: u32 = 128;

const RATES: [u32; 2] = [44_100, 48_000];

/// How strong the tone of `hz` is in `sound` (one side, at `rate`).
fn strength(sound: &[f32], rate: u32, hz: f64) -> f64 {
    let step = std::f64::consts::TAU * hz / f64::from(rate);
    let length = sound.len() as f64;
    let (re, im) = sound.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, sample)| {
        let n = n as f64;
        let sample = f64::from(*sample) * (0.5 - 0.5 * (std::f64::consts::TAU * n / length).cos());
        (re + sample * (step * n).cos(), im + sample * (step * n).sin())
    });
    re.hypot(im) / length
}

fn hz(pitch: f64) -> f64 {
    440.0 * 2_f64.powf((pitch - 69.0) / 12.0)
}

/// `seconds` of the engine's left side.
fn left(engine: &mut WebEngine, rate: u32, seconds: f64) -> Vec<f32> {
    let frames = (seconds * f64::from(rate)) as u64;
    engine.render_interleaved(frames, QUANTUM).into_iter().step_by(2).collect()
}

/// The Salamander Grand's pack, where Keyflow looks for it (`KEYFLOW_PIANO`,
/// else the content folder, Linux's or a Mac's).
fn piano_pack() -> Option<Vec<u8>> {
    let home = std::env::home_dir()?;
    let content = |data: &str| home.join(data).join("FastTrackStudio/content/Salamander Grand.signalpack");
    let places = match std::env::var_os("KEYFLOW_PIANO") {
        Some(named) => vec![named.into()],
        None => vec![content(".local/share"), content("Library/Application Support")],
    };
    let bytes = places.iter().find_map(|place| std::fs::read(place).ok());
    if bytes.is_none() {
        eprintln!("skipped: no piano at {places:?}");
    }
    bytes
}

/// The browser's engine told `heard` as the page tells it, the piano in.
fn piano(rate: u32, heard: &Heard) -> Option<WebEngine> {
    let pack = piano_pack()?;
    let mut engine = WebEngine::new(rate).expect("an engine");
    let song = Telling::default().next(heard, 1.0).song.expect("the first is whole");
    engine.command(Command::Load(Box::new(song))).expect("it plays");
    engine.install_instrument(PIANO, pack).expect("the pack loads");
    Some(engine)
}

/// Each key alone, its first partials strongest at its own pitch and not a
/// semitone or a quarter tone beside it. (Over 88 a piano is tuned sharp.)
#[test]
fn every_key_of_the_piano_sounds_its_own_pitch() {
    for rate in RATES {
        let Some(mut engine) = piano(rate, &Heard::nothing()) else { return };
        let mut wrong = Vec::new();
        for key in 28..=88_u8 {
            engine.command(Command::Strike(vec![key])).expect("struck");
            left(&mut engine, rate, 0.06);
            let sound = left(&mut engine, rate, 0.4);
            let at = |off: f64| -> f64 {
                let partial = |n: u32| strength(&sound, rate, hz(f64::from(key) + off) * f64::from(n));
                (1..=4).map(partial).sum()
            };
            let nearest = [-2.0, -1.0, -0.5, 0.0, 0.5, 1.0, 2.0]
                .into_iter()
                .max_by(|a, b| at(*a).total_cmp(&at(*b)));
            if nearest != Some(0.0) {
                wrong.push((key, nearest));
            }
            left(&mut engine, rate, 0.9);
        }
        assert!(
            wrong.is_empty(),
            "at {rate} Hz these keys sound off by so many semitones: {wrong:?}"
        );
    }
}

/// A chart, and by hand what each of its strokes is: how many quarters into
/// the chart, its bass, the notes over it (a melody's named with its octave).
type Case = (&'static str, &'static str, &'static [(f64, &'static str)]);

const CASES: &[Case] = &[
    (
        "triads, a seventh and a slash chord",
        "#C 120bpm 4/4\n\nVS 5\nDm\nG7\nC\nF#m\nC/E\n",
        &[
            (0.0, "D: D F A"),
            (4.0, "G: G B D F"),
            (8.0, "C: C E G"),
            (12.0, "F#: F# A C#"),
            (16.0, "E: C E G"),
        ],
    ),
    (
        "sevenths and extensions",
        "#C 120bpm 4/4\n\nVS 7\nCmaj7\nAm7\nBm7b5\nCsus4\nC6\nCadd9\nG9\n",
        &[
            (0.0, "C: C E G B"),
            (4.0, "A: A C E G"),
            (8.0, "B: B D F A"),
            (12.0, "C: C F G"),
            (16.0, "C: C E G A"),
            (20.0, "C: C E G D"),
            (24.0, "G: G B D F A"),
        ],
    ),
    (
        "flats",
        "#Eb 120bpm 4/4\n\nVS 4\nEb\nCm7\nAb/C\nBb7\n",
        &[
            (0.0, "Eb: Eb G Bb"),
            (4.0, "C: C Eb G Bb"),
            (8.0, "C: Ab C Eb"),
            (12.0, "Bb: Bb D F Ab"),
        ],
    ),
    (
        "sharps",
        "#E 120bpm 4/4\n\nVS 4\nE\nC#m\nB/D#\nF#m7\n",
        &[
            (0.0, "E: E G# B"),
            (4.0, "C#: C# E G#"),
            (8.0, "D#: B D# F#"),
            (12.0, "F#: F# A C# E"),
        ],
    ),
    (
        "numbers",
        "#A 120bpm 4/4\n\nVS 5\n1\n4\n6m\n5/7\n5\n",
        &[
            (0.0, "A: A C# E"),
            (4.0, "D: D F# A"),
            (8.0, "F#: F# A C#"),
            (12.0, "G#: E G# B"),
            (16.0, "E: E G# B"),
        ],
    ),
    (
        "two chords in a bar, and one on its last beat",
        "#C 120bpm 4/4\n\nVS 2\nC // F //\nG /// Am /\n",
        &[(0.0, "C: C E G"), (2.0, "F: F A C"), (4.0, "G: G B D"), (7.0, "A: A C E")],
    ),
    (
        "a melody with its chords",
        "#F 120bpm 4/4\n\nVS 2\n<< F ; m{ C:54 A:44 Bb:44 C:54 } >>\nBb\n",
        &[
            (0.0, "F: F A C + C5"),
            (1.0, "+ A4"),
            (2.0, "+ Bb4"),
            (3.0, "+ C5"),
            (4.0, "Bb: Bb D F"),
        ],
    ),
    (
        "a key change",
        "#C 120bpm 4/4\n\nVS 2\nC\nF\n\nCH 2\n#D\nD\nA/C#\n",
        &[(0.0, "C: C E G"), (4.0, "F: F A C"), (8.0, "D: D F# A"), (12.0, "C#: A C# E")],
    ),
    (
        "a pickup",
        "#C 120bpm 4/4\n\nVS 3\n!T1/4 pickup G\nC\nF\n",
        &[(0.0, "G: G B D"), (1.0, "C: C E G"), (5.0, "F: F A C")],
    ),
    (
        "swing",
        "\\swing = 0.66\n#C 120bpm 4/4\n\nVS 2\nC_8 F_8 G_4 Am_2\nC\n",
        &[
            (0.0, "C: C E G"),
            (0.66, "F: F A C"),
            (1.0, "G: G B D"),
            (2.0, "A: A C E"),
            (4.0, "C: C E G"),
        ],
    ),
    (
        "a repeat",
        "#C 120bpm 4/4\n\nVS 2\n|: C\nG/B :|\n",
        &[(0.0, "C: C E G"), (4.0, "B: G B D"), (8.0, "C: C E G"), (12.0, "B: G B D")],
    ),
];

fn class(name: &str) -> u8 {
    let natural = [0_i16, 2, 4, 5, 7, 9, 11]["CDEFGAB".find(&name[..1]).expect("a letter")];
    let off = match name.as_bytes().get(1) {
        Some(b'#') => 1,
        Some(b'b') => -1,
        _ => 0,
    };
    (natural + off).rem_euclid(12) as u8
}

/// What sounds from where: each start in quarters, and its notes, the lowest first.
fn strokes(heard: &Heard) -> Vec<(f64, Vec<u8>)> {
    let song = Telling::default().next(heard, 1.0).song.expect("the first is whole");
    let item = song.items.on(piano_track(&heard.song)).next().expect("the piano's item");
    let midi = MidiItem::of(item).expect("MIDI");
    let mut by: std::collections::BTreeMap<i64, Vec<u8>> = std::collections::BTreeMap::new();
    for note in midi.notes.values() {
        by.entry(note.start).or_default().push(note.pitch);
    }
    by.into_iter()
        .map(|(start, mut notes)| {
            notes.sort_unstable();
            (start as f64 / midi_item::TICKS_PER_QUARTER as f64, notes)
        })
        .collect()
}

/// What `said` ("D: D F A + C5") asks for: its bass, the notes over it, a melody's pitch.
struct Said {
    bass: Option<u8>,
    chord: Vec<u8>,
    melody: Option<u8>,
}

fn said(said: &str) -> Said {
    let (chord, melody) = said
        .split_once('+')
        .map_or((said, None), |(chord, melody)| (chord, Some(melody.trim())));
    let (bass, notes) = chord.split_once(':').map_or((None, ""), |(bass, notes)| (Some(class(bass)), notes));
    let mut chord: Vec<u8> = notes.split_whitespace().map(class).collect();
    chord.sort_unstable();
    Said {
        bass,
        chord,
        melody: melody.map(|note| class(note) + 12 * (note[note.len() - 1..].parse::<u8>().expect("its octave") + 1)),
    }
}

/// The MIDI the piano is handed is the chords written, no note short and
/// none beside them, each held until the next.
#[test]
fn a_chart_is_handed_over_as_the_notes_its_chords_say() {
    let mut wrong = Vec::new();
    for (what, text, wanted) in CASES {
        let chart = OpenChart::new("Pitches", &format!("Pitches - Test\n{text}"));
        let got = strokes(&heard(&chart).expect(what));
        let right = got.len() == wanted.len()
            && got.iter().zip(*wanted).all(|((at, notes), (on, name))| {
                let said = said(name);
                let mut notes = notes.clone();
                if let Some(melody) = said.melody {
                    match notes.iter().rposition(|note| *note == melody) {
                        Some(n) => drop(notes.remove(n)),
                        None => return false,
                    }
                }
                let bass = said.bass.is_none_or(|bass| notes.first().is_some_and(|low| low % 12 == bass));
                let mut over: Vec<u8> = notes.iter().skip(1).map(|note| note % 12).collect();
                over.sort_unstable();
                (at - on).abs() < 0.01 && bass && over == said.chord
            });
        if !right {
            wrong.push(format!("{what}: {got:?}, wanted {wanted:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The sound itself: every note of every chord is heard at its own pitch, as
/// it is struck and still just before the next one.
#[test]
fn every_note_written_is_heard_at_its_pitch_until_the_next() {
    for rate in RATES {
        let mut wrong = Vec::new();
        for (what, text, _) in &CASES[..4] {
            let heard = heard(&OpenChart::new("Pitches", &format!("Pitches - Test\n{text}"))).expect(what);
            let Some(mut engine) = piano(rate, &heard) else { return };
            let strokes = strokes(&heard);
            engine.command(Command::Transport(TransportAction::Play)).expect("it plays");
            let sound = left(&mut engine, rate, strokes.len() as f64 * 2.0 + 0.5);
            for (at, notes) in &strokes {
                // A quarter is half a second at 120.
                for (when, from) in [("struck", at * 0.5 + 0.05), ("held", at * 0.5 + 1.55)] {
                    let from = (from * f64::from(rate)) as usize;
                    let window = &sound[from..from + (0.4 * f64::from(rate)) as usize];
                    for note in notes {
                        let own = strength(window, rate, hz(f64::from(*note)));
                        for beside in [note - 1, note + 1] {
                            // Unless something else in the chord has a partial there.
                            let partial =
                                |of: &u8| (1..=12).any(|n| (f64::from(*of) + 12.0 * f64::from(n).log2() - f64::from(beside)).abs() < 0.6);
                            if !notes.iter().any(partial) && strength(window, rate, hz(f64::from(beside))) * 2.0 > own {
                                wrong.push(format!("{what}, at {rate} Hz: {note} of {notes:?} isn't heard {when}, {beside} is"));
                            }
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
