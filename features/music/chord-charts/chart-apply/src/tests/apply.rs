//! A chart laid over a song: old Studio's tests of it (`engine-core/src/
//! prepare.rs:1092`–`1170` at `6985ad98f`: a song in 3/4, a meter change on
//! its bar, a section with a name of its own, a repeat as long as it's
//! played) and new ones: the chart-repeats fixture worked out by hand, a
//! tempo change, a pickup bar, the names, the key, a song laid out
//! already, and text that isn't a chart.

use chord_chart::Chart;
use keyflow_lang::text::chart::parse_chart;

use crate::{Applied, END, NotApplied, SECTIONS_LANE, SONG_LANE, apply, apply_with_lyrics, layout};
use marker::{MarkId, Region};
use project::{ProjectAction, ProjectState};
use song_key::Key;
use tempo_map::{TempoAction, TempoMap, TimeSignature};

/// `reference/6985ad98f/sessions/chart-repeats/chart-repeats.kf`.
const REPEATS: &str = "Repeats - Fixtures\n120bpm 4/4 #C\n\nVS 4\n|: C | G :| F C\n\nCH 2\nF G\n";

fn spans(text: &str) -> Vec<(String, f64, f64, u32)> {
    layout(text)
        .expect("laid out")
        .sections
        .into_iter()
        .map(|s| (s.name, s.start, s.end, s.bars))
        .collect()
}

/// The meters on the tempo map, `(seconds, n, d)`, the opening one at 0.
fn meters(tempo: &TempoMap) -> Vec<(f64, u32, u32)> {
    let mut out = vec![(0.0, tempo.signature.numerator, tempo.signature.denominator)];
    out.extend(
        tempo
            .points()
            .iter()
            .filter_map(|p| p.signature.map(|s| ((p.at * 1000.0).round() / 1000.0, s.numerator, s.denominator))),
    );
    out
}

fn ids() -> impl FnMut() -> u64 {
    let mut next = 1000;
    move || {
        next += 1;
        next
    }
}

/// `state` with the chart laid over it, and what laying it took.
fn laid(text: &str, state: &ProjectState) -> (ProjectState, Applied) {
    let applied = apply(text, "Song", state, &mut ids()).expect("applied");
    (state.apply_all(&applied.actions).expect("the actions run"), applied)
}

fn named(state: &ProjectState, lane: u32) -> Vec<(String, f64, f64)> {
    state
        .marks
        .regions()
        .iter()
        .filter(|r| r.lane == Some(lane))
        .map(|r| (r.name.clone(), r.start, r.end))
        .collect()
}

fn marker_at(state: &ProjectState, name: &str) -> Option<f64> {
    state.marks.markers().iter().find(|m| m.name == name).map(|m| m.at)
}

#[test]
fn the_repeat_fixture_is_twenty_seconds_with_its_repeat_played() {
    // 120 bpm in 4/4: a bar is 2 s. The verse writes 4 bars, its first two
    // repeated: 6 played (0-12 s); the chorus 2 (12-16 s); `=END` 4 s on.
    let (state, applied) = laid(REPEATS, &ProjectState::default());
    assert_eq!(named(&state, SECTIONS_LANE), [("VS".into(), 0.0, 12.0), ("CH".into(), 12.0, 16.0)]);
    assert_eq!(
        named(&state, SONG_LANE),
        [("Repeats".into(), 0.0, 20.0)],
        "the song, named by its chart"
    );
    assert_eq!(
        ["COUNT-IN", "SONGSTART", "SONGEND", END].map(|m| marker_at(&state, m)),
        [Some(0.0), Some(0.0), Some(16.0), Some(20.0)]
    );
    assert_eq!(state.tempo, TempoMap::constant(120.0, TimeSignature::COMMON));
    assert_eq!(state.key.key(), Some(Key::major(0)));
    assert_eq!(state.chart.text.as_deref(), Some(REPEATS), "the chart kept in the song");
    assert_eq!(state.marks.lanes(), ["SONG", "SECTIONS", "MARKS"]);
    assert_eq!(
        (applied.applied.sections, applied.applied.bpm, applied.applied.song_start),
        (2, 120.0, 0.0)
    );
    assert_eq!(applied.layout.sections.iter().map(|s| s.bars).collect::<Vec<_>>(), [6, 2]);
}

#[test]
fn laid_again_it_changes_nothing() {
    let (once, _) = laid(REPEATS, &ProjectState::default());
    let again = apply(REPEATS, "Song", &once, &mut ids()).expect("applied");
    assert!(again.actions.is_empty(), "{:#?}", again.actions);
}

#[test]
fn the_chart_replaces_the_song_s_sections_and_tempo_and_leaves_the_rest() {
    let mut state = ProjectState::default();
    let old = |id, start, end, name: &str, lane| Region {
        lane,
        ..Region::new(MarkId(id), start, end, name)
    };
    let actions = [
        ProjectAction::Marker(marker::MarkerAction::AddRegion {
            region: old(1, 0.0, 30.0, "Verse", None),
        }),
        ProjectAction::Marker(marker::MarkerAction::AddRegion {
            region: old(2, 0.0, 8.0, "Chorus", Some(SECTIONS_LANE)),
        }),
        ProjectAction::Marker(marker::MarkerAction::AddRegion {
            region: old(3, 2.0, 4.0, "Guitar solo", Some(5)),
        }),
        ProjectAction::Marker(marker::MarkerAction::AddMarker {
            marker: marker::Marker::new(MarkId(4), 9.0, "SONGEND"),
        }),
        ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
            bpm: 90.0,
            signature: TimeSignature::new(6, 8),
            points: Vec::new(),
        }),
    ];
    state = state.apply_all(&actions).unwrap();
    let (laid, _) = laid(REPEATS, &state);
    let mut names: Vec<&str> = laid.marks.regions().iter().map(|r| r.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["CH", "Guitar solo", "Repeats", "VS"],
        "the song's own lanes laid again; another lane's region kept"
    );
    assert_eq!(marker_at(&laid, "SONGEND"), Some(16.0));
    assert_eq!(laid.marks.markers().iter().filter(|m| m.name == "SONGEND").count(), 1);
    assert_eq!(laid.tempo, TempoMap::constant(120.0, TimeSignature::COMMON));
}

#[test]
fn a_chart_in_three_four_is_three_four_from_the_start() {
    // Old: `a_chart_in_three_four_is_three_four_from_the_start`. 90 bpm in
    // 3/4: a bar is 2 s; two of count-in.
    let laid = layout("Waltz Song - Test\n#A 90bpm 3/4\n\nCount 2\n\nVS 4\nA\nD\nE\nA\n").unwrap();
    assert_eq!(meters(&laid.tempo), [(0.0, 3, 4)]);
    assert_eq!(laid.song_start, 4.0);
    assert_eq!((laid.sections[0].start, laid.song_end), (4.0, 12.0));
}

#[test]
fn a_meter_change_lands_on_its_bar_after_the_opening_meter() {
    // Old: same name. 60 bpm: a 4/4 bar is 4 s, a 3/4 bar 3 s. Count 1
    // (4 s), then IN: a bar of 4/4, a bar of 3/4, a bar of 4/4.
    let laid = layout("Meter Song - Test\n#C 60bpm 4/4\n\nCount 1\n\nIN 3\nC\n!T3/4 F\n!T4/4 G\n").unwrap();
    assert_eq!(meters(&laid.tempo), [(0.0, 4, 4), (8.0, 3, 4), (11.0, 4, 4)]);
    assert!(laid.tempo.points().iter().all(|p| p.bpm == 60.0), "one tempo throughout");
}

#[test]
fn a_section_with_a_name_of_its_own_keeps_it() {
    // Old: same name.
    let names: Vec<String> = spans("Named Song - Test\n#C 120bpm 4/4\n\nVS 2\nC\nG\n\n[End] 1\nC\n")
        .into_iter()
        .map(|s| s.0)
        .collect();
    assert_eq!(names, ["VS", "End"]);
}

#[test]
fn a_repeat_lasts_as_long_as_it_is_played() {
    // Old: same name. 60 bpm 4/4: a bar is 4 s. VS 2 bars (0-8 s), OUT 2
    // written bars played 3 times (8-32 s), [End] 1 bar (32-36 s).
    let spans = spans("Vamp Song - Test\n#C 60bpm 4/4\n\nVS 2\nC\nG\n\nOUT 2\n|: F | G :|x3\n\n[End] 1\nC\n");
    let times: Vec<(f64, f64, u32)> = spans.iter().map(|s| (s.1, s.2, s.3)).collect();
    assert_eq!(times, [(0.0, 8.0, 2), (8.0, 32.0, 6), (32.0, 36.0, 1)]);
}

#[test]
fn a_tempo_change_is_on_the_map_at_its_bar() {
    // 120 bpm (2 s bars) for two bars, then 60 (4 s bars): the verse 0-12,
    // the chorus 12-16. Old Studio stamped only the meter here.
    let text = "Song - Artist\n120bpm 4/4 #C\n\nVS 4\nC G\n->60bpm F C\n\nCH 1\nG\n";
    let laid = layout(text).unwrap();
    assert_eq!(laid.tempo.bpm, 120.0, "the opening tempo, not the one the chart ends in");
    let points: Vec<(f64, f64, bool)> = laid.tempo.points().iter().map(|p| (p.at, p.bpm, p.signature.is_some())).collect();
    assert_eq!(points, [(4.0, 60.0, false)]);
    let spans: Vec<(f64, f64)> = spans(text).iter().map(|s| (s.1, s.2)).collect();
    assert_eq!(spans, [(0.0, 12.0), (12.0, 16.0)]);
    let bar_4 = laid
        .tempo
        .seconds_at_bar(tempo_map::BarPosition {
            bar: 4,
            beat: 1,
            fraction: 0.0,
        })
        .0;
    assert!((bar_4 - 8.0).abs() < 1e-9, "the map's bars are the chart's: bar 4 at {bar_4}");
}

#[test]
fn a_pickup_bar_is_a_short_bar_and_the_song_is_counted_from_it() {
    // A bar of 1/4 before the verse's 4/4, at 120 bpm: half a second, then
    // 2 s bars.
    let laid = layout("Pickup - Test\n120bpm 4/4 #G\n\nVS 3\n!T1/4 D\n!T4/4 G C\n").unwrap();
    assert_eq!(meters(&laid.tempo), [(0.0, 4, 4), (0.0, 1, 4), (0.5, 4, 4)]);
    assert_eq!((laid.sections[0].start, laid.sections[0].end, laid.song_end), (0.0, 4.5, 4.5));
    let bar_2 = laid
        .tempo
        .seconds_at_bar(tempo_map::BarPosition {
            bar: 2,
            beat: 1,
            fraction: 0.0,
        })
        .0;
    assert!(
        (bar_2 - 0.5).abs() < 1e-9,
        "the pickup is bar 1, half a second long: bar 2 at {bar_2}"
    );
}

#[test]
fn sections_are_numbered_and_lettered_as_old_studio_named_them() {
    let names: Vec<String> = spans("Song - Test\n120bpm 4/4 #C\n\nVS 1\nC\n\nVS 1\nG\n\nCH 1\nF\n\nVS 1\nC\n\nBR 1\nA\n")
        .into_iter()
        .map(|s| s.0)
        .collect();
    assert_eq!(names, ["VS 1A", "VS 1B", "CH", "VS 2", "BR"]);
}

#[test]
fn the_chart_s_key_is_the_song_s_from_the_start() {
    let laid = layout("Song - Test\n120bpm 4/4 #F#m\n\nVS 1\nF#m\n").unwrap();
    assert_eq!(
        laid.key,
        Some(Key {
            root: 6,
            minor: true,
            sharps: true
        })
    );
    // Keyflow reads a chart with no key as in C, and old Studio set C so.
    assert_eq!(layout("Song - Test\n120bpm 4/4\n\nVS 1\nC\n").unwrap().key, Some(Key::major(0)));
}

#[test]
fn text_that_isn_t_a_chart_isn_t_laid() {
    let not = apply("these are just some words\n", "Song", &ProjectState::default(), &mut ids());
    assert!(matches!(not, Err(NotApplied::NoBars | NotApplied::DoesNotRead(_))), "{not:?}");
}

#[test]
fn the_chart_shown_keeps_step_with_the_sections_laid() {
    // What `read.get_chart` shows (chart-reader) starts each section's
    // first bar where its region starts.
    for text in [REPEATS, "Waltz Song - Test\n#A 90bpm 3/4\n\nCount 2\n\nVS 4\nA\nD\nE\nA\n"] {
        let laid = layout(text).unwrap();
        let shown = chart_reader::written("Song", text).unwrap();
        for section in &laid.sections {
            assert!(
                shown.bars.iter().any(|bar| (bar.start - section.start).abs() < 1e-9),
                "{}: no bar at {}",
                section.name,
                section.start
            );
        }
        assert_eq!(shown.bars.last().map(|bar| bar.end), Some(laid.song_end));
    }
}

/// The chart item's bytes by beat, its text events, and the item.
type ChartItem = (Vec<(f64, Vec<u8>)>, Vec<(f64, String)>, item::Item);

/// The chart item on Chart/CHORD: `(start beats, pitches)` per chord and
/// its text events `(beats, text)`.
fn chart_item(state: &ProjectState) -> ChartItem {
    let folder = state
        .tracks
        .all()
        .iter()
        .find(|t| t.parent.is_none() && t.name == crate::midi::FOLDER)
        .expect("the chart's folder")
        .id;
    let chord = state
        .tracks
        .all()
        .iter()
        .find(|t| t.parent == Some(folder) && t.name == "CHORD")
        .expect("its CHORD track")
        .id;
    let item = state.items.on(chord).next().expect("the chart item").clone();
    let content = midi_item::MidiItem::of(&item).expect("MIDI");
    let mut chords: std::collections::BTreeMap<i64, Vec<u8>> = std::collections::BTreeMap::new();
    for note in content.notes.values() {
        chords.entry(note.start).or_default().push(note.pitch);
        assert_eq!((note.velocity, note.channel), (85, 0));
    }
    let chords = chords
        .into_iter()
        .map(|(at, mut p)| {
            p.sort_unstable();
            (at as f64 / 960.0, p)
        })
        .collect();
    let mut texts: Vec<(f64, String)> = content
        .events
        .values()
        .filter_map(|e| match &e.body {
            midi_item::Body::Text { text, .. } => Some((e.at as f64 / 960.0, text.clone())),
            _ => None,
        })
        .collect();
    texts.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    (chords, texts, item)
}

#[test]
fn the_chart_is_reflected_as_midi_on_every_pass_of_its_bars() {
    // chart-repeats at 120 in 4/4: a bar is 4 quarters. Keyflow reads its
    // verse `|: C | G :| F C` as four bars C, G, "F C" and a spacer (`s`,
    // filling VS 4): played C G C G (the repeat), F and C two quarters
    // each, then a silent bar; the chorus F G. Root in octave 4.
    let (state, _) = laid(REPEATS, &ProjectState::default());
    let (chords, texts, item) = chart_item(&state);
    let (c, g, f) = (vec![60, 64, 67], vec![67, 71, 74], vec![65, 69, 72]);
    assert_eq!(
        chords,
        [
            (0.0, c.clone()),
            (4.0, g.clone()),
            (8.0, c.clone()),
            (12.0, g.clone()),
            (16.0, f.clone()),
            (18.0, c),
            (24.0, f),
            (28.0, g)
        ]
    );
    let symbols: Vec<(f64, &str)> = texts
        .iter()
        .filter(|(_, t)| t.len() == 1)
        .map(|(at, t)| (*at, t.as_str()))
        .collect();
    assert_eq!(
        symbols,
        [
            (0.0, "C"),
            (4.0, "G"),
            (8.0, "C"),
            (12.0, "G"),
            (16.0, "F"),
            (18.0, "C"),
            (24.0, "F"),
            (28.0, "G")
        ]
    );
    assert!(
        texts.contains(&(0.0, "VS".into())) && texts.contains(&(24.0, "CH".into())),
        "the sections as markers: {texts:?}"
    );
    assert!(texts.contains(&(0.0, "KEY: C".into())));
    assert_eq!((item.position, item.length), (0.0, 16.0), "the song's bars");
    assert_eq!(midi_conventions::Role::of(&item.data), Some(midi_conventions::Role::Chart));
    assert_eq!(
        item.data.get(midi_conventions::chart::SOURCE),
        Some(&item::KindValue::Text(REPEATS.into())),
        "the chart's text with it"
    );
}

#[test]
fn chords_split_a_bar_by_their_durations_or_evenly_and_a_count_in_holds_none() {
    // 120 in 4/4 with two bars of count-in (4 s): the verse's first bar
    // C G evenly (2 quarters each from 8), its second Am held whole.
    let (state, _) = laid(
        "Song - Test\n120bpm 4/4 #C\n\nCount 2\n\nVS 2\nC G | Am\n",
        &ProjectState::default(),
    );
    let (chords, _, _) = chart_item(&state);
    assert_eq!(
        chords,
        [(8.0, vec![60, 64, 67]), (10.0, vec![67, 71, 74]), (12.0, vec![69, 72, 76])]
    );
}

#[test]
fn sections_and_song_markers_wear_old_studio_s_colours() {
    let (state, _) = laid(REPEATS, &ProjectState::default());
    let color = |name: &str| state.marks.regions().iter().find(|r| r.name == name).and_then(|r| r.color);
    let bright = |kind| {
        let c = chord_chart::sections::colors_for_section_type(&kind).bright;
        (u32::from(c.r()) << 16) | (u32::from(c.g()) << 8) | u32::from(c.b())
    };
    assert_eq!(color("VS"), Some(bright(chord_chart::sections::SectionType::Verse)));
    assert_eq!(color("CH"), Some(bright(chord_chart::sections::SectionType::Chorus)));
    assert_ne!(color("VS"), color("CH"));
    let marker = |name: &str| state.marks.markers().iter().find(|m| m.name == name).and_then(|m| m.color);
    assert_eq!(
        [marker("COUNT-IN"), marker("SONGSTART"), marker("SONGEND"), marker(END)],
        [Some(0xEC4899), Some(0x22C55E), Some(0x475569), Some(0xDC2626)]
    );
    // Laid again: nothing, colours included.
    assert!(apply(REPEATS, "Song", &state, &mut ids()).unwrap().actions.is_empty());
}

#[test]
fn a_dal_segno_is_followed_and_each_bar_is_in_its_own_key() {
    // 2 s bars: the verse in C, the chorus in D, back to the segno (bar 2), out at To Coda, the coda in D.
    let text =
        "Song - Test\n120bpm 4/4 #C\n\nVS 3\nI | ^\"Segno\" IV | ^\"To Coda\" V\n\nCH 1 #D\n^\"D.S. al Coda\" I\n\nOUT 1\n^\"Coda\" I\n";
    let (state, applied) = laid(text, &ProjectState::default());
    let layout = &applied.layout;
    let played: Vec<(usize, usize, u32)> = layout.bars.iter().map(|bar| (bar.section, bar.index, bar.pass)).collect();
    assert_eq!(
        played,
        [(0, 0, 1), (0, 1, 1), (0, 2, 1), (1, 0, 1), (0, 1, 2), (0, 2, 2), (2, 0, 1)]
    );
    assert_eq!(layout.song_end - layout.song_start, 14.0);
    let sections: Vec<(&str, f64)> = layout
        .sections
        .iter()
        .map(|section| (section.name.as_str(), section.start))
        .collect();
    assert_eq!(sections, [("VS 1", 0.0), ("CH", 6.0), ("VS 2", 8.0), ("OUT", 12.0)]);
    // In D for the chorus, C again back in the verse, D for the coda.
    let keys: Vec<(f64, Key)> = layout.key_changes.iter().map(|change| (change.at, change.key)).collect();
    assert_eq!(keys, [(6.0, Key::major(2)), (8.0, Key::major(0)), (12.0, Key::major(2))]);
    let (chords, _, _) = chart_item(&state);
    let roots: Vec<i32> = chords.iter().map(|(_, notes)| i32::from(notes[0]) % 12).collect();
    assert_eq!(roots, [0, 5, 7, 2, 5, 7, 2], "each numeral in the key of its own bar");
    // Laid again: nothing changes.
    assert!(apply(text, "Song", &state, &mut ids()).unwrap().actions.is_empty());
}

#[test]
fn every_key_change_is_the_song_s_from_its_bar() {
    // 120 in 4/4 (2 s bars): the verse in C, the chorus in D from its
    // first bar (4 s), however the change is written; its chords spelt
    // and voiced in D.
    for text in [
        "Song - Test\n120bpm 4/4 #C\n\nVS 2\nC G\n\nCH 2 #D\nD A\n",
        "Song - Test\n120bpm 4/4 #C\n\nVS 2\nC G\n#D\nCH 2\nD A\n",
    ] {
        let (state, applied) = laid(text, &ProjectState::default());
        assert_eq!(
            state.key.changes(),
            [
                song_key::KeyChange {
                    at: 0.0,
                    key: Key::major(0)
                },
                song_key::KeyChange {
                    at: 4.0,
                    key: Key::major(2)
                }
            ],
            "{text}"
        );
        assert_eq!(applied.layout.key_changes.len(), 1);
        let (chords, texts, _) = chart_item(&state);
        assert_eq!(&chords[2..], [(8.0, vec![62, 66, 69]), (12.0, vec![69, 73, 76])]);
        assert!(
            texts.contains(&(0.0, "KEY: C".into())) && texts.contains(&(8.0, "KEY: D".into())),
            "{texts:?}"
        );
    }
    // Roman numerals follow the key they're played in: I is D in D.
    let (state, _) = laid("Song - Test\n120bpm 4/4 #C\n\nVS 1\nI\n\nCH 1 #D\nI\n", &ProjectState::default());
    let (chords, _, _) = chart_item(&state);
    assert_eq!(chords, [(0.0, vec![60, 64, 67]), (4.0, vec![62, 66, 69])]);
}

#[test]
fn a_tempo_change_inside_a_bar_is_on_the_map_at_its_beat() {
    // Two beats at 120 (1 s), two at 60 (2 s): bar 1 is 3 s, bar 2 at 60.
    // The change is at 1 s, on the map exactly: beat 3 is at 1 s, bar 2
    // at 3 s, and nothing averaged.
    let laid = layout("Song - Artist\n120bpm 4/4 #C\n\nVS 2\nC // ->60bpm G // F\n").unwrap();
    let points: Vec<(f64, f64)> = laid.tempo.points().iter().map(|p| (p.at, p.bpm)).collect();
    assert_eq!(points, [(1.0, 60.0)]);
    let at = |beats: f64| laid.tempo.seconds_at(time::Beats(beats)).0;
    assert!((at(2.0) - 1.0).abs() < 1e-9 && (at(4.0) - 3.0).abs() < 1e-9 && (at(8.0) - 7.0).abs() < 1e-9);
    assert_eq!((laid.sections[0].start, laid.sections[0].end), (0.0, 7.0));
}

const LRC: &str = "[00:00.00]Line one\n[00:02.00]Line two\n[00:05.00]\n[00:06.00]Line three\n";

#[test]
fn the_lyrics_are_lyric_events_on_their_own_track() {
    // chart-repeats (0-16 s, 2 s a bar at 120: 2 quarters a second).
    let applied = apply_with_lyrics(REPEATS, Some(LRC), "Song", &ProjectState::default(), &mut ids()).unwrap();
    let state = ProjectState::default().apply_all(&applied.actions).unwrap();
    let folder = state
        .tracks
        .all()
        .iter()
        .find(|t| t.parent.is_none() && t.name == crate::midi::FOLDER)
        .unwrap()
        .id;
    let track = state
        .tracks
        .all()
        .iter()
        .find(|t| t.parent == Some(folder) && t.name == "Lyrics")
        .expect("the Lyrics track")
        .id;
    let item = state.items.on(track).next().unwrap();
    assert_eq!(midi_conventions::Role::of(&item.data), Some(midi_conventions::Role::Lyrics));
    let content = midi_item::MidiItem::of(item).unwrap();
    assert!(content.notes.is_empty());
    let lines = midi_conventions::lyrics::lines(content.events.values(), 32 * 960);
    assert_eq!(
        lines,
        [
            (0, 4 * 960, "Line one".into()),
            (4 * 960, 10 * 960, "Line two".into()),
            (12 * 960, 32 * 960, "Line three".into())
        ],
        "the gap at 5 s ends line two"
    );
    // Laid again with them: nothing.
    assert!(
        apply_with_lyrics(REPEATS, Some(LRC), "Song", &state, &mut ids())
            .unwrap()
            .actions
            .is_empty()
    );
}

#[test]
fn an_anchor_moves_the_lyrics_onto_its_section() {
    // The anchor puts "Line three" on the chorus's downbeat (12 s): every
    // line moves 6 s with it.
    let lrc = format!("[#anchor: CH | 0 | Line three]\n{LRC}");
    let laid = layout(REPEATS).unwrap();
    let (lines, placed) = crate::lyric_lines(&lrc, &laid);
    assert_eq!(placed, Some(true));
    let starts: Vec<f64> = lines.iter().map(|l| l.0).collect();
    assert_eq!(starts, [6.0, 8.0, 12.0]);
    assert_eq!(crate::lyric_lines(LRC, &laid).1, None, "no anchor");
}

/// Laying a chart takes several new ids (the Chart folder, its parts, their
/// items). An id source that repeats itself is the caller's bug: it panics
/// and says so, where it once spun forever (chart-editing's tests passed
/// `|| 5000` and hung CI for hours).
#[test]
#[should_panic(expected = "twice in a row")]
fn an_id_source_that_repeats_itself_panics_rather_than_spinning() {
    // Never returns: the panic is what is tested.
    let _ = apply(REPEATS, "Song", &ProjectState::default(), &mut || 5000);
}

/// Each section's region id, by its name.
fn section_ids(state: &ProjectState) -> Vec<(String, MarkId)> {
    state
        .marks
        .regions()
        .iter()
        .filter(|r| r.lane == Some(SECTIONS_LANE))
        .map(|r| (r.name.clone(), r.id))
        .collect()
}

#[test]
fn a_section_the_chart_still_has_keeps_its_region_and_its_id() {
    // The chart's sections are the song's regions, never a copy: an edit
    // moves, lengthens and renames them in place.
    let (once, _) = laid(REPEATS, &ProjectState::default());
    let before = section_ids(&once);
    // A bar more in the verse: the chorus moves, both keep their ids.
    let longer = REPEATS.replace("F C\n", "F C G\n").replace("VS 4", "VS 5");
    let (twice, applied) = laid(&longer, &once);
    assert_eq!(section_ids(&twice), before, "the same regions");
    assert!(
        !applied.actions.iter().any(|a| matches!(
            a,
            ProjectAction::Marker(marker::MarkerAction::RemoveRegion { .. } | marker::MarkerAction::AddRegion { .. })
        )),
        "changed in place, none removed or made: {:#?}",
        applied.actions
    );
    assert_eq!(named(&twice, SECTIONS_LANE), [("VS".into(), 0.0, 14.0), ("CH".into(), 14.0, 18.0)]);
    // A section added before the chorus: the chorus keeps its id; the new one is new.
    let bridged = longer.replace("\nCH 2", "\nBR 1\nEm\n\nCH 2");
    let (thrice, _) = laid(&bridged, &twice);
    let after = section_ids(&thrice);
    assert_eq!(
        after.iter().find(|(name, _)| name == "CH").map(|(_, id)| *id),
        before.iter().find(|(name, _)| name == "CH").map(|(_, id)| *id),
        "{after:?}"
    );
    assert_eq!(after.len(), 3);
    // Taken out again: only the bridge's region goes.
    let (back, _) = laid(&longer, &thrice);
    assert_eq!(section_ids(&back), before);
}

#[test]
fn repeats_and_endings_come_back_from_the_chart_item() {
    for body in [
        "VS 6\n|: G | Em7 | [1] C | D :| [2] C | G",
        "VS 5\n|: Am7 | [1:2] D7 | D7 :| [2:2] D7 | G",
        "VS 4\n|: G | C :|x3 D | G",
        "VS 4\n|: G | C :|: D | G :|",
        "VS 4\n|: G | [1,2] C | D :|x3 [3] D",
        "VS 6\n|: [1] R1*3 :| [2] R1*2 | G",
        "VS 2\n|: G | D :|\n\nCH 2\n|: C | T3/4 D :|\n\nOUT 1\nG",
    ] {
        let text = format!("Song - Test\n120bpm 4/4 #G\n\nCount 1\n\n{body}\n");
        let chart = parse_chart(&text).expect("reads");
        let laid = layout(&text).expect("is laid");
        let back = chart_midi::read(&chart_midi::write(&chart, &laid.bars)).expect("reads back");
        let shape = |chart: &Chart| chart_midi::shape::shape(chart);
        let again = parse_chart(&back).unwrap_or_else(|why| panic!("{why}\n{back}"));
        assert_eq!(shape(&chart).differences(&shape(&again)), [], "{body}\ncame back\n{back}");
        assert_eq!(layout(&back).expect("is laid").bars, laid.bars, "played the same:\n{back}");
    }
}

#[test]
fn a_rit_is_a_ramp_in_the_song_s_tempo_map() {
    use tempo_map::TempoShape;
    use time::Seconds;
    // 120 to 60 over two bars, then back: 2 s, 5.333 s at 90 on the way, 2 s.
    let laid = layout("Slow - Test\n#C 120bpm 4/4\n\nVS\nC\nrit 1..+1 ->60bpm\nF\nG\na tempo\nC\n").unwrap();
    let ends = 2.0 + 8.0 * 60.0 / 90.0;
    let points = laid.tempo.points();
    assert_eq!(points.len(), 3, "{points:?}");
    assert_eq!((points[0].at, points[0].bpm, points[0].shape), (2.0, 120.0, TempoShape::Linear));
    assert!((points[1].at - ends).abs() < 1e-4 && points[1].bpm == 60.0, "{points:?}");
    assert!((points[2].at - ends).abs() < 1e-6 && points[2].bpm == 120.0, "{points:?}");
    assert!(
        (laid.tempo.tempo_at(Seconds((2.0 + ends) / 2.0)) - 90.0).abs() < 0.01,
        "halfway in time"
    );
    assert!(
        (laid.tempo.beats_at(Seconds(ends)).0 - 12.0).abs() < 1e-3,
        "the map's third barline is the chart's"
    );
    assert!((laid.song_end - (ends + 2.0)).abs() < 1e-6);
}
