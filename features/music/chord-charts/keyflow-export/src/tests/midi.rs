//! What is in the MIDI file, read back with midly.

use std::collections::BTreeMap;

use midly::{Format as FileFormat, MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};

use super::{chart, charts::CASES};
use crate::{Format, export};

/// A sounding note: its track, its start and length in quarters, its pitch and strength.
#[derive(Debug, Clone, PartialEq)]
struct Heard {
    track: String,
    at: f64,
    length: f64,
    pitch: u8,
    velocity: u8,
}

#[derive(Debug, Default)]
struct Read {
    format_one: bool,
    tracks: Vec<String>,
    notes: Vec<Heard>,
    /// Beats a minute, and where.
    tempos: Vec<(f64, f64)>,
    meters: Vec<(f64, u8, u8)>,
    markers: Vec<(f64, String)>,
    words: Vec<(f64, String)>,
    ends: f64,
}

impl Read {
    fn of(text: &str) -> Read {
        let bytes = export(&chart(text), Format::Midi).bytes;
        let file = Smf::parse(&bytes).expect("the export is a MIDI file");
        let Timing::Metrical(division) = file.header.timing else {
            panic!("counted in quarters")
        };
        let quarters = |ticks: u32| (f64::from(ticks) / f64::from(division.as_int()) * 1000.0).round() / 1000.0;
        let mut out = Read {
            format_one: file.header.format == FileFormat::Parallel,
            ..Read::default()
        };
        for track in &file.tracks {
            let (mut at, mut name) = (0, String::new());
            let mut on: BTreeMap<(u8, u8), (u32, u8)> = BTreeMap::new();
            for event in track {
                at += event.delta.as_int();
                let say = |text: &[u8]| String::from_utf8(text.to_vec()).expect("its words are text");
                match event.kind {
                    TrackEventKind::Meta(MetaMessage::TrackName(text)) => name = say(text),
                    TrackEventKind::Meta(MetaMessage::Tempo(micros)) => out
                        .tempos
                        .push((quarters(at), (60e6 / f64::from(micros.as_int()) * 100.0).round() / 100.0)),
                    TrackEventKind::Meta(MetaMessage::TimeSignature(beats, power, _, _)) => {
                        out.meters.push((quarters(at), beats, 1 << power))
                    }
                    TrackEventKind::Meta(MetaMessage::Marker(text)) => out.markers.push((quarters(at), say(text))),
                    TrackEventKind::Meta(MetaMessage::Lyric(text)) => out.words.push((quarters(at), say(text))),
                    TrackEventKind::Meta(MetaMessage::EndOfTrack) => out.ends = out.ends.max(quarters(at)),
                    TrackEventKind::Midi { channel, message } => match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            assert!(
                                on.insert((channel.as_int(), key.as_int()), (at, vel.as_int())).is_none(),
                                "{name}: {key} struck while it sounds at {at}"
                            );
                        }
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            let (from, velocity) = on.remove(&(channel.as_int(), key.as_int())).expect("a note that ends has begun");
                            assert!(at > from, "{name}: a note with no length");
                            out.notes.push(Heard {
                                track: name.clone(),
                                at: quarters(from),
                                length: quarters(at - from),
                                pitch: key.as_int(),
                                velocity,
                            });
                        }
                        _ => {}
                    },
                    _ => {}
                }
            }
            assert!(on.is_empty(), "{name}: every note ends");
            out.tracks.push(name);
        }
        out.notes.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.pitch.cmp(&b.pitch)));
        out
    }

    /// When `track`'s notes start, each time once.
    fn starts(&self, track: &str) -> Vec<f64> {
        let mut out: Vec<f64> = self.notes.iter().filter(|note| note.track == track).map(|note| note.at).collect();
        out.dedup();
        out
    }

    fn sung(&self) -> Vec<(f64, f64, u8)> {
        self.notes
            .iter()
            .filter(|note| note.track == "Melody")
            .map(|note| (note.at, note.length, note.pitch))
            .collect()
    }
}

const HEAD: &str = "Made Up - Nobody\n#C 120bpm 4/4 treble\n\n";

fn of(bars: &str) -> Read {
    Read::of(&format!("{HEAD}{bars}\n"))
}

#[test]
fn every_chart_is_a_file_whose_notes_all_end() {
    for case in CASES {
        let read = Read::of(case.text);
        assert!(read.format_one, "{}", case.name);
        assert!(!read.notes.is_empty() && !read.markers.is_empty(), "{}", case.name);
        assert!(
            read.notes.iter().all(|note| note.at + note.length <= read.ends + 0.001),
            "{}: inside the song",
            case.name
        );
    }
}

#[test]
fn a_chart_back_from_musicxml_plays_the_same() {
    for case in CASES {
        let xml = export(&chart(case.text), Format::MusicXml).bytes;
        let back = keyflow_import::import("trip.musicxml", &xml).expect("the export reads").text;
        let (first, again) = (Read::of(case.text), Read::of(&back));
        assert_eq!(first.sung(), again.sung(), "{}: its melodies", case.name);
        assert_eq!(
            (first.tempos, first.meters, first.ends),
            (again.tempos, again.meters, again.ends),
            "{}: its tempos and meters",
            case.name
        );
        // A tie or a pull may be struck in other pieces; what sounds isn't.
        let sounding = |read: &[Heard], at: f64| {
            let mut pitches: Vec<u8> = read
                .iter()
                .filter(|note| note.track == "Chords" && note.at <= at && at < note.at + note.length)
                .map(|note| note.pitch % 12)
                .collect();
            pitches.sort_unstable();
            pitches.dedup();
            pitches
        };
        for tick in 0..(first.ends * 8.0) as u32 {
            let at = f64::from(tick) / 8.0 + 0.03;
            assert_eq!(
                sounding(&first.notes, at),
                sounding(&again.notes, at),
                "{}: its chords at quarter {at}",
                case.name
            );
        }
    }
}

#[test]
fn a_chord_is_struck_when_it_is_heard() {
    assert_eq!(of("VS\nC // 'G //\nF_4 r4 F_2").starts("Chords"), [0.0, 1.5, 4.0, 6.0]);
    let played = of("VS\nC\n");
    let mut names: Vec<u8> = played.notes.iter().map(|note| note.pitch % 12).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, [0, 4, 7], "a C chord is C, E and G");
}

#[test]
fn repeats_and_endings_are_played_out() {
    let played = of("VS\n|: C | [1] G :| [2] F |\n\nCH\nC\n");
    assert_eq!(played.ends, 20.0);
    assert_eq!(played.starts("Chords"), [0.0, 4.0, 8.0, 12.0, 16.0]);
    let markers: Vec<_> = played
        .markers
        .iter()
        .filter(|(_, name)| name.contains("Chorus"))
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(markers, [16.0]);
}

#[test]
fn jumps_are_taken() {
    let played = Read::of(CASES.iter().find(|case| case.name == "jumps").expect("the chart").text);
    // The intro, five bars of verse, back to its first, on to "To Coda", the coda's two.
    assert_eq!(played.ends, 4.0 * (1.0 + 5.0 + 3.0 + 2.0));
}

#[test]
fn tempos_and_meters_are_where_they_change() {
    let played = Read::of(CASES.iter().find(|case| case.name == "changes").expect("the chart").text);
    assert_eq!(played.tempos, [(0.0, 100.0), (22.0, 80.0)]);
    assert_eq!(played.meters, [(0.0, 4, 4), (8.0, 3, 4), (14.0, 4, 4)]);
    let rocking = Read::of("Rocking - Nobody\n#D 4.=60bpm 6/8\n\nVS\nD G\n");
    assert_eq!(rocking.tempos, [(0.0, 90.0)], "sixty dotted quarters are ninety quarters");
    let plain = Read::of("Rocking - Nobody\n#D 90bpm 6/8\n\nVS\nD_4. ->120bpm G_4.\n");
    assert_eq!(plain.tempos, [(0.0, 90.0), (1.5, 120.0)], "a tempo is quarters in any meter");
    assert_eq!(rocking.ends, 6.0);
}

#[test]
fn melodies_have_a_track_of_their_own_with_ties_joined_and_words() {
    let played = of("VS\n<< C ; m{ E:44 G:48-. A:48 G:42~ } >>\n<< F ; m{ ~G:44 F:42. } >>\n[lyrics lrc]\n@1 Pa- @1:2 per @1:3 boat");
    assert_eq!(played.tracks, ["Made Up", "Chords", "Melody"]);
    assert_eq!(
        played.sung(),
        [(0.0, 1.0, 64), (1.0, 0.25, 67), (1.5, 0.5, 69), (2.0, 3.0, 67), (5.0, 3.0, 65)]
    );
    let words: Vec<(f64, &str)> = played.words.iter().map(|(at, text)| (*at, text.trim())).collect();
    assert_eq!(words, [(0.0, "Pa-"), (1.0, "per"), (2.0, "boat")]);
}

#[test]
fn dynamics_accents_and_hairpins_are_how_hard_it_is_struck() {
    let played = of("VS\ndyn p\nC\ndyn f\nC\nC_4 >C_4 C_2\n");
    let hard = |at: f64| played.notes.iter().find(|note| note.at == at).expect("a note there").velocity;
    assert!(hard(0.0) < hard(4.0), "p is softer than f");
    assert!(hard(8.0) < hard(9.0), "an accent is harder");
    let grows = of("VS\ndyn p\nhairpin < 1..4\nC_4 C_4 C_4 C_4\ndyn f\nC\n");
    let hard: Vec<u8> = [0.0, 1.0, 2.0, 3.0, 4.0]
        .iter()
        .map(|at| grows.notes.iter().find(|note| note.at == *at).expect("a note there").velocity)
        .collect();
    assert!(hard.is_sorted() && hard[0] < hard[2] && hard[2] < hard[4], "{hard:?}");
}

#[test]
fn a_count_in_is_clicks_before_the_first_bar() {
    let played = of("Count 1\n\nVS\nC\n");
    assert!(played.tracks.iter().any(|name| name == "Count-in"), "{:?}", played.tracks);
    assert_eq!(played.starts("Count-in"), [0.0, 1.0, 2.0, 3.0]);
    assert_eq!(played.starts("Chords"), [4.0]);
}

#[test]
fn swing_delays_the_second_half_of_a_beat() {
    let played = of("\\swing 0.6667\n\nVS\nC_8 C_8 C_4 C_2\n");
    let starts = played.starts("Chords");
    assert!((starts[1] - 0.667).abs() < 0.002, "{starts:?}");
    assert_eq!(starts[2], 1.0);
}

#[test]
fn a_feel_is_played_from_its_bar_on() {
    let starts = of("VS\nC_8 C_8 C_4 C_2\n^\"Swing\" C_8 C_8 C_4 C_2\n^\"Straight\" C_8 C_8 C_4 C_2\n").starts("Chords");
    assert_eq!((starts[1], starts[9]), (0.5, 8.5), "{starts:?}");
    assert!((starts[5] - 4.667).abs() < 0.002, "{starts:?}");
}

#[test]
fn what_a_midi_file_has_no_place_for_is_said() {
    let out = export(&chart(&format!("{HEAD}VS\n\"Soft\" C\nG_1 \\fermata\n")), Format::Midi);
    assert_eq!(
        out.losses,
        [
            "Words over and under the staff (1 in the chart): a MIDI file has no page",
            "Fermatas (1 in the chart): each is played its written length"
        ]
    );
    let out = export(&chart(&format!("{HEAD}VS\n|: C :|\n")), Format::Midi);
    assert_eq!(
        (out.losses.len(), out.notes),
        (0, vec!["Repeats, endings and road signs: played out".to_owned()])
    );
}

#[test]
fn a_rit_is_a_tempo_event_every_eighth() {
    let played = of("VS\nC\nrit 1..4 ->60bpm\nC\na tempo\nC\n");
    let before = played.tempos[0].1;
    let slowing: Vec<(f64, f64)> = played.tempos.iter().copied().filter(|(at, _)| (4.0..8.0).contains(at)).collect();
    assert_eq!(
        slowing.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        [4.0, 4.5, 5.0, 5.5, 6.0, 6.5, 7.0, 7.5]
    );
    assert!(slowing.windows(2).all(|pair| pair[1].1 < pair[0].1), "{slowing:?}");
    assert!(slowing[0].1 < before && slowing[7].1 > 60.0);
    let seconds: f64 = slowing.iter().map(|(_, bpm)| 30.0 / bpm).sum();
    assert!(
        (seconds - 4.0 * 120.0 / (before + 60.0)).abs() < 1e-3,
        "as long as the change makes it"
    );
    assert_eq!(played.tempos.last(), Some(&(8.0, before)), "a tempo");
}

#[test]
fn a_note_after_a_tie_to_nothing_is_struck_as_marked() {
    let played = of("VS\n<< C ; m{ C:44~ D:44 C:42-> } >>\n");
    let tune: Vec<u8> = played
        .notes
        .iter()
        .filter(|note| note.track == "Melody")
        .map(|note| note.velocity)
        .collect();
    assert!(tune[2] > tune[0], "the accent is heard: {tune:?}");
}

#[test]
fn a_bass_written_as_a_number_is_played() {
    let named = of("VS\nC/E\n");
    let numbered = of("VS\n1/3\n");
    let pitches = |read: &Read| {
        let mut pitches: Vec<u8> = read
            .notes
            .iter()
            .filter(|note| note.track == "Chords")
            .map(|note| note.pitch)
            .collect();
        pitches.sort_unstable();
        pitches
    };
    assert_eq!(pitches(&numbered), pitches(&named));
}

#[test]
fn cue_notes_are_not_played() {
    let read = of("VS\n<< C ; m{ cue C:52 G:42 } >>\n");
    assert!(read.notes.iter().all(|note| note.track != "Melody"));
}
