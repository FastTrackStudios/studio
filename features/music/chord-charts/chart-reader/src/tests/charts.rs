//! The chart a song shows: written (its sections, count-in, and a repeat's
//! passes as the next bars along) or generated from its sections and tempo
//! map, which Keyflow reads back as the same sections and bars.

use crate::{Heard, Song, cue, generated, shown, shown_marked, written};
use marker::{MarkId, Marker, Region};
use song_chart::{ChartSource, SongChart};
use tempo_map::{TempoMap, TempoPoint, TimeSignature};

/// 120 bpm, 2 s bars: a verse whose two bars repeat, then a chorus.
const REPEAT: &str = "Song - Artist\n120bpm 4/4 #C\n\nVS 4\n|: C | G :| F C\n\nCH 2\nF G\n";

fn at(text: &str, t: f64) -> Option<(u32, u32, u32, String)> {
    let bar = written("", text).unwrap().at(t).bar?;
    Some((bar.bar, bar.written.unwrap(), bar.pass.unwrap(), bar.section))
}

#[test]
fn a_written_chart_says_its_sections_as_it_writes_them() {
    let read = written("From the song", REPEAT).unwrap();
    let sections: Vec<(&str, i32, u32)> = read
        .summary
        .sections
        .iter()
        .map(|s| (s.name.as_str(), s.first_bar, s.bars))
        .collect();
    assert_eq!(sections, [("Verse", 1, 4), ("Chorus", 5, 2)]);
    assert_eq!((read.summary.source, read.summary.count_in), (ChartSource::Chart, 0));
    assert_eq!(read.summary.title, "Song", "the chart's own title");
    assert_eq!(read.summary.text, REPEAT);
}

#[test]
fn a_repeat_s_second_pass_is_the_next_bars_along() {
    assert_eq!(at(REPEAT, 0.5), Some((1, 1, 1, "Verse".into())));
    assert_eq!(
        at(REPEAT, 4.5),
        Some((3, 1, 2, "Verse".into())),
        "the written bar again, second pass"
    );
    assert_eq!(at(REPEAT, 8.5), Some((5, 3, 1, "Verse".into())));
    assert_eq!(
        at(REPEAT, 13.0),
        Some((7, 5, 1, "Chorus".into())),
        "past the written end, still the chart"
    );
    assert_eq!(at(REPEAT, 16.0), None, "past the last bar");
}

#[test]
fn a_count_in_comes_before_bar_one() {
    let chart = "Song - Artist\n120bpm 4/4 #C\n\ncount 1\n\nVS 2\nC G\n";
    assert_eq!(written("", chart).unwrap().summary.count_in, 1);
    assert_eq!(at(chart, 1.0), None);
    assert_eq!(at(chart, 2.5), Some((1, 1, 1, "Verse".into())));
}

fn region(id: u64, start: f64, end: f64, name: &str) -> Region {
    Region::new(MarkId(id), start, end, name)
}

/// A song of `regions` on `tempo`, with no key and no notes.
fn song<'a>(regions: &'a [Region], tempo: &'a TempoMap) -> Song<'a> {
    Song {
        title: "Song",
        regions,
        tempo,
        key: None,
        notes: &[],
    }
}

#[test]
fn a_song_nobody_charted_shows_its_sections_bars_and_reads_back() {
    // 120 in 4/4: 2 s bars. Two bars before the intro, a gap after it.
    let regions = [
        region(1, 4.0, 12.0, "Intro"),
        region(2, 16.0, 32.0, "Verse 1"),
        region(3, 32.0, 36.0, "Tag (big)"),
    ];
    let tempo = TempoMap::default();
    let read = shown(&SongChart::default(), &song(&regions, &tempo));
    assert_eq!((read.summary.source, read.summary.count_in), (ChartSource::Generated, 2));
    let sections: Vec<(&str, i32, u32)> = read
        .summary
        .sections
        .iter()
        .map(|s| (s.name.as_str(), s.first_bar, s.bars))
        .collect();
    assert_eq!(sections, [("Intro", 1, 4), ("", 5, 2), ("Verse 1", 7, 8), ("Tag (big)", 15, 2)]);
    // Keyflow reads the text as the same sections and bars.
    let again = written("Song", &read.summary.text).unwrap_or_else(|why| panic!("{why}\n{}", read.summary.text));
    assert_eq!(again.summary.count_in, 2);
    let bars: Vec<u32> = again.summary.sections.iter().map(|s| s.bars).collect();
    assert_eq!(bars, [4, 2, 8, 2], "{}", read.summary.text);
    // Its bars are the song's: bar 1 is at 4 s.
    let place = read.at(17.0).bar.unwrap();
    assert_eq!(
        (place.bar, place.section.as_str(), place.start, place.end),
        (7, "Verse 1", 16.0, 18.0)
    );
    assert_eq!(read.at(3.0).bar, None, "in the count-in");
}

/// A section named with punctuation Keyflow's bracket can't carry (a comma
/// ends the header: `[Ode to Joy, orchestrated here] 24` reads as no
/// header, its bars joining the section before) is written without it, so
/// the chart reads back with every section and bar.
#[test]
fn a_section_named_with_a_comma_still_reads_back_as_a_section() {
    let regions = [
        region(1, 0.0, 8.0, "Fanfare"),
        region(2, 10.0, 18.0, "Ode to Joy (Beethoven, orchestrated here)"),
        region(3, 20.0, 24.0, "Going Home: coda!"),
    ];
    let tempo = TempoMap::default();
    let read = generated(&song(&regions, &tempo));
    let again = written("Song", &read.summary.text).unwrap_or_else(|why| panic!("{why}\n{}", read.summary.text));
    let sections: Vec<u32> = again.summary.sections.iter().map(|s| s.bars).collect();
    assert_eq!(sections, [4, 1, 4, 1, 2], "{}", read.summary.text);
    assert!(
        read.summary.text.contains("[Ode to Joy Beethoven orchestrated here] 4"),
        "{}",
        read.summary.text
    );
}

#[test]
fn a_meter_change_is_written_where_the_tempo_map_has_one() {
    let mut three = TempoPoint::new(8.0, 120.0);
    three.signature = Some(TimeSignature::new(3, 4));
    let tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [three]);
    let regions = [region(1, 0.0, 8.0, "Verse"), region(2, 8.0, 14.0, "Chorus")];
    let read = generated(&song(&regions, &tempo));
    assert!(read.summary.text.contains("T3/4 s4 s4 s4"), "{}", read.summary.text);
    let bars: Vec<u32> = read.summary.sections.iter().map(|s| s.bars).collect();
    assert_eq!(bars, [4, 4]);
    let chorus = read.at(9.0).bar.unwrap();
    assert_eq!((chorus.start, chorus.end), (8.0, 9.5), "a bar of 3/4 at 120");
    let again = written("Song", &read.summary.text).unwrap_or_else(|why| panic!("{why}\n{}", read.summary.text));
    assert_eq!(again.bars.len(), 8);
}

#[test]
fn a_chart_with_no_sections_shows_the_generated_one() {
    let chart = SongChart {
        text: Some("Just a title\n".into()),
        document: None,
    };
    let (regions, tempo) = ([region(1, 0.0, 4.0, "Intro")], TempoMap::default());
    let read = shown(&chart, &song(&regions, &tempo));
    assert_eq!(read.summary.source, ChartSource::Generated);
}

/// A chord's notes from `start` to `end` quarters.
fn chord(pitches: &[u8], start: f64, end: f64) -> Vec<Heard> {
    pitches
        .iter()
        .map(|&pitch| Heard {
            start,
            end,
            pitch,
            velocity: 90,
        })
        .collect()
}

/// The generated chart's bar lines, after its header and section line.
fn bar_lines(text: &str) -> Vec<&str> {
    text.lines()
        .skip_while(|l| !l.starts_with("VERSE"))
        .skip(1)
        .filter(|l| !l.is_empty())
        .collect()
}

#[test]
fn a_song_s_notes_give_its_chart_chords_per_bar() {
    // 120 in 4/4 (4 quarters a bar), a verse of four bars: C, G, then Am
    // and F sharing bar 3 (F held through bar 4), bar 4 starting nothing.
    let notes: Vec<Heard> = [
        chord(&[60, 64, 67], 0.0, 4.0),
        chord(&[55, 59, 62], 4.0, 8.0),
        chord(&[57, 60, 64], 8.0, 10.0),
        chord(&[53, 57, 60], 10.0, 16.0),
    ]
    .concat();
    let (regions, tempo) = ([region(1, 0.0, 8.0, "Verse")], TempoMap::default());
    let read = generated(&Song {
        notes: &notes,
        key: Some(song_key::Key::major(0)),
        ..song(&regions, &tempo)
    });
    assert_eq!(bar_lines(&read.summary.text), ["C", "G", "Am F |", "F"], "{}", read.summary.text);
    assert!(
        read.summary.text.contains("120bpm 4/4 #C"),
        "the key in the header: {}",
        read.summary.text
    );
    // Keyflow reads it back: one section of four bars, the chords in them.
    let again = written("Song", &read.summary.text).unwrap_or_else(|why| panic!("{why}\n{}", read.summary.text));
    assert_eq!(again.bars.len(), 4);
    let chart = keyflow_lang::text::chart::parse_chart(&read.summary.text).unwrap();
    let symbols: Vec<Vec<String>> = chart.sections[0]
        .measures()
        .iter()
        .map(|m| m.chords.iter().map(|c| c.full_symbol.clone()).collect())
        .collect();
    assert_eq!(symbols, [vec!["C"], vec!["G"], vec!["Am", "F"], vec!["F"]]);
}

#[test]
fn the_parts_together_make_the_chord_and_the_key_spells_it() {
    // A bass's Eb under a pad's G and Bb: one Eb chord between them,
    // spelt Eb in Eb (not D#), as an orchestra's parts would sound it.
    let notes: Vec<Heard> = [chord(&[39], 0.0, 4.0), chord(&[67, 70], 0.0, 4.0)].concat();
    let (regions, tempo) = ([region(1, 0.0, 2.0, "Intro")], TempoMap::default());
    let read = generated(&Song {
        notes: &notes,
        key: Some(song_key::Key::major(3)),
        ..song(&regions, &tempo)
    });
    assert!(read.summary.text.contains("#Eb"), "{}", read.summary.text);
    let line = read.summary.text.lines().last().unwrap();
    assert_eq!(line, "Eb", "{}", read.summary.text);
    // With no notes, a bar is slashes, as before.
    let bare = generated(&song(&regions, &tempo));
    assert_eq!(bare.summary.text.lines().last(), Some("s4 s4 s4 s4"));
}

/// A chart written as MIDI (as `chart-apply` writes the chart item) reads
/// back as the same chart: its sections, bars and chords as written.
#[test]
fn a_chart_item_reads_back_as_its_chart() {
    let text = "Song - Band\n#Eb 100bpm 4/4\n\nCount 1\n\nVS 2\nEb // Cm7 //\nAb_2 'Bb_2\n\nCH 2 #E\nE C#m\n";
    let chart = keyflow_lang::text::chart::parse_chart(text).unwrap();
    let item = chart_midi::write(&chart, &chart_midi::written_bars(&chart));
    let read = crate::from_chart_midi("Song", &item).expect("a chart");
    let original = written("Song", text).unwrap();
    assert_eq!(read.summary.sections, original.summary.sections);
    assert_eq!(read.summary.count_in, 1);
    assert_eq!(read.bars.len(), original.bars.len());
    assert!(
        read.summary.text.contains("Eb // Cm7 //") || read.summary.text.contains("Eb"),
        "{}",
        read.summary.text
    );
    // An item with no chart notation isn't a chart.
    assert!(crate::from_chart_midi("Song", &midi_item::MidiItem::new()).is_none());
    // A written chart still comes first; the item when there's none.
    let regions = [];
    let tempo = TempoMap::default();
    let song = Song {
        title: "Song",
        regions: &regions,
        tempo: &tempo,
        key: None,
        notes: &[],
    };
    let none = SongChart::default();
    assert_eq!(crate::shown_with(&none, &song, Some(&item)).summary.source, ChartSource::Chart);
    assert_eq!(crate::shown_with(&none, &song, None).summary.source, ChartSource::Generated);
}

#[test]
fn a_written_charts_chords_have_their_times() {
    // 120 bpm, 2 s bars, a chord a bar.
    let chart = "Song - Artist\n120bpm 4/4 #Eb\n\nVS 4\nEb | Cm | Ab | Bb\n";
    let chords: Vec<(String, f64, f64)> = crate::written_chords(chart, None)
        .expect("it reads")
        .into_iter()
        .map(|c| (c.name, c.start, c.end))
        .collect();
    assert_eq!(
        chords,
        [
            ("Eb".to_owned(), 0.0, 2.0),
            ("Cm".into(), 2.0, 4.0),
            ("Ab".into(), 4.0, 6.0),
            ("Bb".into(), 6.0, 8.0)
        ]
    );
    // A repeat's second pass is the next bars along.
    let repeated: Vec<String> = crate::written_chords(REPEAT, None)
        .unwrap()
        .into_iter()
        .take(4)
        .map(|c| c.name)
        .collect();
    assert_eq!(repeated, ["C", "G", "C", "G"]);
}

/// Each chord's (name, start, end), rounded to milliseconds.
fn timed(text: &str, tempo: Option<&TempoMap>) -> Vec<(String, f64, f64)> {
    let ms = |s: f64| (s * 1000.0).round() / 1000.0;
    crate::written_chords(text, tempo)
        .expect("it reads")
        .into_iter()
        .map(|c| (c.name, ms(c.start), ms(c.end)))
        .collect()
}

#[test]
fn chords_in_one_bar_sit_on_their_beats_and_a_held_one_lasts_on() {
    // 120 bpm, a beat 0.5 s: C on 1, G on 3 (two beats each), then F held
    // through the next bar, then a bar that rests after beat 2.
    let chart = "Song - Artist\n120bpm 4/4\n\nVS 3\nC // G // | F | Am // r2\n";
    assert_eq!(
        timed(chart, None),
        [
            ("C".to_owned(), 0.0, 1.0),
            ("G".into(), 1.0, 2.0),
            ("F".into(), 2.0, 4.0),
            ("Am".into(), 4.0, 5.0)
        ]
    );
    // The chart says where they fall: C for three beats, G on 4.
    let late = "Song - Artist\n120bpm 4/4\n\nVS 1\nC /// G /\n";
    assert_eq!(timed(late, None), [("C".to_owned(), 0.0, 1.5), ("G".into(), 1.5, 2.0)]);
}

#[test]
fn after_a_count_in_bar_1_is_the_first_chord() {
    // One bar counted in at 120: bar 1 (G) starts at 2 s, its chords its own.
    let chart = "Song - Artist\n120bpm 4/4\n\nCount 1\n\nVS 2\nG | C // D //\n";
    assert_eq!(
        timed(chart, None),
        [("G".to_owned(), 2.0, 4.0), ("C".into(), 4.0, 5.0), ("D".into(), 5.0, 6.0)]
    );
    let song = TempoMap::constant(
        120.0,
        TimeSignature {
            numerator: 4,
            denominator: 4,
        },
    );
    assert_eq!(
        timed(chart, Some(&song)),
        timed(chart, None),
        "the song's bar 2 is the chart's bar 1"
    );
}

#[test]
fn on_the_song_s_tempo_map_the_chords_follow_its_changes() {
    // The chart says 120, the song plays its first bar at 120 and from 2 s
    // at 60 (a beat 1 s): bar 2 lasts 4 s, its G on beat 3 is at 4 s.
    let chart = "Song - Artist\n120bpm 4/4\n\nVS 2\nC | F // G //\n";
    let song = TempoMap::from_points(
        120.0,
        TimeSignature {
            numerator: 4,
            denominator: 4,
        },
        [tempo_map::TempoPoint::new(2.0, 60.0)],
    );
    assert_eq!(
        timed(chart, Some(&song)),
        [("C".to_owned(), 0.0, 2.0), ("F".into(), 2.0, 4.0), ("G".into(), 4.0, 6.0)]
    );
}

/// A song with no chords written still has its chart: its sections (a name
/// of several words as it is named), bar numbers, tempo and meter, and the
/// band's cues where the song's markers put them (a hit, a stop on beat 3);
/// the drum hits found in the audio and the song's bookmarks aren't cues.
#[test]
fn a_song_with_no_chords_has_a_structure_chart_with_its_cues() {
    // 120 in 4/4: 2 s bars.
    let regions = [region(1, 0.0, 8.0, "Intro"), region(2, 8.0, 16.0, "Bridge Instrumental")];
    let markers: Vec<Marker> = [
        (0.0, "SONGSTART"),
        (2.0, ">"),
        (2.0, "kick"),
        (4.0, "snare 53%"),
        (5.0, "stop"),
        (9.0, "Cut"),
        (16.0, "=END"),
    ]
    .iter()
    .enumerate()
    .map(|(n, (at, name))| Marker::new(MarkId(100 + n as u64), *at, *name))
    .collect();
    let tempo = TempoMap::default();
    let read = shown_marked(&SongChart::default(), &song(&regions, &tempo), &markers);
    let text = &read.summary.text;
    assert_eq!(read.summary.source, ChartSource::Generated);
    assert!(text.contains("120bpm 4/4"), "its tempo and meter: {text}");
    assert!(
        text.contains("INTRO 4") && text.contains("[Bridge Instrumental] 4"),
        "its sections, each named as it is: {text}"
    );
    // A bar is a line of slashes (a space a beat), any cue before them.
    let bars: Vec<&str> = text.lines().filter(|line| line.ends_with("s4")).collect();
    assert_eq!(bars.len(), 8, "a line a bar: {text}");
    assert!(bars[1].starts_with("\"Hit\""), "the hit on bar 2: {:?}", bars[1]);
    assert!(bars[2].starts_with("\"Stop 3\""), "the stop on beat 3 of bar 3: {:?}", bars[2]);
    assert!(bars[4].starts_with("\"Cut 3\""), "a cue named as it is: {:?}", bars[4]);
    for not in ["kick", "snare", "SONGSTART", "END"] {
        assert!(!text.contains(not), "{not} is no cue: {text}");
    }
    let back = written("Song", text).expect("it reads as a chart");
    assert_eq!(
        back.summary.sections.iter().map(|s| (s.name.as_str(), s.bars)).collect::<Vec<_>>(),
        [("Intro", 4), ("Bridge Instrumental", 4)]
    );
}

#[test]
fn a_cue_is_what_the_band_plays_not_what_was_found() {
    assert_eq!(cue(">"), Some("Hit".into()));
    assert_eq!(cue("stop"), Some("Stop".into()));
    assert_eq!(cue("Band back"), Some("Band back".into()));
    for found in [
        "kick",
        "snare 53%",
        "crash 80%",
        "tom",
        "SONGSTART",
        "SONGEND",
        "=END",
        "COUNT-IN",
        "  ",
    ] {
        assert_eq!(cue(found), None, "{found}");
    }
}

#[test]
fn a_chords_notes_are_its_own_and_its_bass() {
    let set = |notes: &[u8]| notes.iter().fold(0u16, |set, note| set | 1 << note);
    let key = Some(song_key::Key::major(7));
    assert_eq!(crate::chord_pitches("A", None), Some((9, set(&[9, 1, 4]))));
    assert_eq!(crate::chord_pitches("Fm7", None), Some((5, set(&[5, 8, 0, 3]))));
    assert_eq!(crate::chord_pitches("C/D", None), Some((0, set(&[0, 4, 7, 2]))));
    assert_eq!(crate::chord_pitches("4", key), Some((0, set(&[0, 4, 7]))), "the fourth of G");
    assert_eq!(crate::chord_pitches("4", None), None, "a numeral with no key");
}
