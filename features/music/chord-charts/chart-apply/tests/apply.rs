//! A chart laid over a song: old Studio's tests of it (`engine-core/src/
//! prepare.rs:1092`–`1170` at `6985ad98f`: a song in 3/4, a meter change on
//! its bar, a section with a name of its own, a repeat as long as it's
//! played) and new ones: the chart-repeats fixture worked out by hand, a
//! tempo change, a pickup bar, the names, the key, a song laid out
//! already, and text that isn't a chart.

use chart_apply::{Applied, END, NotApplied, SECTIONS_LANE, SONG_LANE, apply, layout};
use marker::{MarkId, Region};
use project::{ProjectAction, ProjectState};
use song_key::Key;
use tempo_map::{TempoAction, TempoMap, TimeSignature};

/// `reference/6985ad98f/sessions/chart-repeats/chart-repeats.kf`.
const REPEATS: &str = "Repeats - Fixtures\n120bpm 4/4 #C\n\nVS 4\n|: C | G :| F C\n\nCH 2\nF G\n";

fn spans(text: &str) -> Vec<(String, f64, f64, u32)> {
    layout(text).expect("laid out").sections.into_iter().map(|s| (s.name, s.start, s.end, s.bars)).collect()
}

/// The meters on the tempo map, `(seconds, n, d)`, the opening one at 0.
fn meters(tempo: &TempoMap) -> Vec<(f64, u32, u32)> {
    let mut out = vec![(0.0, tempo.signature.numerator, tempo.signature.denominator)];
    out.extend(tempo.points().iter().filter_map(|p| p.signature.map(|s| ((p.at * 1000.0).round() / 1000.0, s.numerator, s.denominator))));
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
    state.marks.regions().iter().filter(|r| r.lane == Some(lane)).map(|r| (r.name.clone(), r.start, r.end)).collect()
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
    assert_eq!(named(&state, SONG_LANE), [("Repeats".into(), 0.0, 20.0)], "the song, named by its chart");
    assert_eq!(
        ["COUNT-IN", "SONGSTART", "SONGEND", END].map(|m| marker_at(&state, m)),
        [Some(0.0), Some(0.0), Some(16.0), Some(20.0)]
    );
    assert_eq!(state.tempo, TempoMap::constant(120.0, TimeSignature::COMMON));
    assert_eq!(state.key.key(), Some(Key::major(0)));
    assert_eq!(state.chart.text.as_deref(), Some(REPEATS), "the chart kept in the song");
    assert_eq!(state.marks.lanes(), ["SONG", "SECTIONS", "MARKS"]);
    assert_eq!((applied.applied.sections, applied.applied.bpm, applied.applied.song_start), (2, 120.0, 0.0));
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
    let old = |id, start, end, name: &str, lane| Region { lane, ..Region::new(MarkId(id), start, end, name) };
    let actions = [
        ProjectAction::Marker(marker::MarkerAction::AddRegion { region: old(1, 0.0, 30.0, "Verse", None) }),
        ProjectAction::Marker(marker::MarkerAction::AddRegion { region: old(2, 0.0, 8.0, "Chorus", Some(SECTIONS_LANE)) }),
        ProjectAction::Marker(marker::MarkerAction::AddRegion { region: old(3, 2.0, 4.0, "Guitar solo", Some(5)) }),
        ProjectAction::Marker(marker::MarkerAction::AddMarker { marker: marker::Marker::new(MarkId(4), 9.0, "SONGEND") }),
        ProjectAction::Tempo(TempoAction::ReplaceTempoMap { bpm: 90.0, signature: TimeSignature::new(6, 8), points: Vec::new() }),
    ];
    state = state.apply_all(&actions).unwrap();
    let (laid, _) = laid(REPEATS, &state);
    let mut names: Vec<&str> = laid.marks.regions().iter().map(|r| r.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["CH", "Guitar solo", "Repeats", "VS"], "the song's own lanes laid again; another lane's region kept");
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
    let names: Vec<String> = spans("Named Song - Test\n#C 120bpm 4/4\n\nVS 2\nC\nG\n\n[End] 1\nC\n").into_iter().map(|s| s.0).collect();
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
    let bar_4 = laid.tempo.seconds_at_bar(tempo_map::BarPosition { bar: 4, beat: 1, fraction: 0.0 }).0;
    assert!((bar_4 - 8.0).abs() < 1e-9, "the map's bars are the chart's: bar 4 at {bar_4}");
}

#[test]
fn a_pickup_bar_is_a_short_bar_and_the_song_is_counted_from_it() {
    // A bar of 1/4 before the verse's 4/4, at 120 bpm: half a second, then
    // 2 s bars.
    let laid = layout("Pickup - Test\n120bpm 4/4 #G\n\nVS 3\n!T1/4 D\n!T4/4 G C\n").unwrap();
    assert_eq!(meters(&laid.tempo), [(0.0, 4, 4), (0.0, 1, 4), (0.5, 4, 4)]);
    assert_eq!((laid.sections[0].start, laid.sections[0].end, laid.song_end), (0.0, 4.5, 4.5));
    let bar_2 = laid.tempo.seconds_at_bar(tempo_map::BarPosition { bar: 2, beat: 1, fraction: 0.0 }).0;
    assert!((bar_2 - 0.5).abs() < 1e-9, "the pickup is bar 1, half a second long: bar 2 at {bar_2}");
}

#[test]
fn sections_are_numbered_and_lettered_as_old_studio_named_them() {
    let names: Vec<String> = spans("Song - Test\n120bpm 4/4 #C\n\nVS 1\nC\n\nVS 1\nG\n\nCH 1\nF\n\nVS 1\nC\n\nBR 1\nA\n").into_iter().map(|s| s.0).collect();
    assert_eq!(names, ["VS 1A", "VS 1B", "CH", "VS 2", "BR"]);
}

#[test]
fn the_chart_s_key_is_the_song_s_from_the_start() {
    let laid = layout("Song - Test\n120bpm 4/4 #F#m\n\nVS 1\nF#m\n").unwrap();
    assert_eq!(laid.key, Some(Key { root: 6, minor: true, sharps: true }));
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
            assert!(shown.bars.iter().any(|bar| (bar.start - section.start).abs() < 1e-9), "{}: no bar at {}", section.name, section.start);
        }
        assert_eq!(shown.bars.last().map(|bar| bar.end), Some(laid.song_end));
    }
}

/// The chart item on Keyflow/CHORD: `(start beats, pitches)` per chord and
/// its text events `(beats, text)`.
fn chart_item(state: &ProjectState) -> (Vec<(f64, Vec<u8>)>, Vec<(f64, String)>, item::Item) {
    let folder = state.tracks.all().iter().find(|t| t.parent.is_none() && t.name == "Keyflow").expect("the Keyflow folder").id;
    let chord = state.tracks.all().iter().find(|t| t.parent == Some(folder) && t.name == "CHORD").expect("its CHORD track").id;
    let item = state.items.on(chord).next().expect("the chart item").clone();
    let content = midi_item::MidiItem::of(&item).expect("MIDI");
    let mut chords: std::collections::BTreeMap<i64, Vec<u8>> = std::collections::BTreeMap::new();
    for note in content.notes.values() {
        chords.entry(note.start).or_default().push(note.pitch);
        assert_eq!((note.velocity, note.channel), (85, 0));
    }
    let chords = chords.into_iter().map(|(at, mut p)| { p.sort_unstable(); (at as f64 / 960.0, p) }).collect();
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
    assert_eq!(chords, [(0.0, c.clone()), (4.0, g.clone()), (8.0, c.clone()), (12.0, g.clone()), (16.0, f.clone()), (18.0, c), (24.0, f), (28.0, g)]);
    let symbols: Vec<(f64, &str)> = texts.iter().filter(|(_, t)| t.len() == 1).map(|(at, t)| (*at, t.as_str())).collect();
    assert_eq!(symbols, [(0.0, "C"), (4.0, "G"), (8.0, "C"), (12.0, "G"), (16.0, "F"), (18.0, "C"), (24.0, "F"), (28.0, "G")]);
    assert!(texts.contains(&(0.0, "VS".into())) && texts.contains(&(24.0, "CH".into())), "the sections as markers: {texts:?}");
    assert!(texts.contains(&(0.0, "KEY: C".into())));
    assert_eq!((item.position, item.length), (0.0, 16.0), "the song's bars");
    assert_eq!(midi_conventions::Role::of(&item.data), Some(midi_conventions::Role::Chart));
    assert_eq!(item.data.get(midi_conventions::chart::SOURCE), Some(&item::KindValue::Text(REPEATS.into())), "the chart's text with it");
}

#[test]
fn chords_split_a_bar_by_their_durations_or_evenly_and_a_count_in_holds_none() {
    // 120 in 4/4 with two bars of count-in (4 s): the verse's first bar
    // C G evenly (2 quarters each from 8), its second Am held whole.
    let (state, _) = laid("Song - Test\n120bpm 4/4 #C\n\nCount 2\n\nVS 2\nC G | Am\n", &ProjectState::default());
    let (chords, _, _) = chart_item(&state);
    assert_eq!(chords, [(8.0, vec![60, 64, 67]), (10.0, vec![67, 71, 74]), (12.0, vec![69, 72, 76])]);
}
