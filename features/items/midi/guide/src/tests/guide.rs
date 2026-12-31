//! The guide's rules: old Studio's one test of its guide (The Plague counted
//! into each section on its downbeat, `engine-domain/src/guide/mod.rs:782`
//! at `6985ad98f`), its count-out, and properties over any song: every beat
//! has one click, nothing on a track overlaps the next note, and the same
//! song gives the same items.
#![allow(clippy::excessive_precision, reason = "The Plague's section starts as the old test wrote them")]

use player_click::Every;

use crate::{GuideNote, MOST_CLICKS, Options, Section, Song, click_notes, click_through, items, notes, segments};
use midi_conventions::{Cue, Role, click, count};
use proptest::prelude::*;
use tempo_map::{TempoMap, TempoPoint, TimeSignature};

/// "The Plague": 165 bpm in 4/4, its sections as the session has them.
const TEMPO: f64 = 165.0;
const SECTIONS: [(&str, f64); 13] = [
    ("IN A", 2.909_090_909_090_9),
    ("IN B", 32.0),
    ("VS 1", 43.636_363_636_363_63),
    ("CH 1", 66.909_090_909_090_91),
    ("VS 2", 78.545_454_545_454_55),
    ("CH 2", 101.818_181_818_181_81),
    ("BR", 125.090_909_090_909_09),
    ("BR B", 136.727_272_727_272_72),
    ("SOLO", 148.363_636_363_636_37),
    ("BD", 171.636_363_636_363_65),
    ("BD B", 183.272_727_272_727_28),
    ("CH 3", 194.909_090_909_090_93),
    ("OUT", 218.181_818_181_818_19),
];
const SONG_END: f64 = 231.272_727_272_727_27;

fn the_plague() -> Song {
    Song {
        sections: SECTIONS
            .iter()
            .enumerate()
            .map(|(i, (name, start))| Section::named(*start, SECTIONS.get(i + 1).map_or(SONG_END, |next| next.1), name))
            .collect(),
        start: SECTIONS[0].1,
        end: SONG_END,
        count_in: None,
    }
}

fn on(notes: &[GuideNote], role: Role) -> Vec<(f64, u8, u8)> {
    notes
        .iter()
        .filter(|n| n.role == role)
        .map(|n| (n.at, n.pitch, n.velocity))
        .collect()
}

#[test]
fn the_guide_counts_into_each_section_on_its_downbeat() {
    let notes = notes(
        &the_plague(),
        &TempoMap::constant(TEMPO, TimeSignature::COMMON),
        &Options::default(),
    );
    let (counts, cues) = (on(&notes, Role::Count), on(&notes, Role::Guide));
    let beat = 60.0 / TEMPO;
    let bar = 4.0 * beat;
    let at = |list: &[(f64, u8, u8)], time: f64, pitch: u8| {
        list.iter()
            .find(|(t, p, _)| *p == pitch && (t - time).abs() < 0.001)
            .map(|(_, _, v)| *v)
    };
    for (name, start) in SECTIONS {
        for k in 0..4u8 {
            let time = f64::from(k).mul_add(beat, start - bar);
            assert!(
                at(&counts, time, count::note(k + 1).unwrap()).is_some(),
                "{name}: count {} at {time:.3}",
                k + 1
            );
        }
        assert!(
            cues.iter()
                .any(|(t, p, _)| *p != Cue::Ending.note() && (t - (start - bar)).abs() < 0.001),
            "{name}: announced on the count's 1"
        );
        assert_eq!(
            at(&counts, start - bar, count::note(1).unwrap()),
            Some(count::UNDER_CUE_VELOCITY),
            "{name}: the cue says the 1"
        );
    }
    assert!(
        counts.iter().all(|(t, _, _)| *t >= SECTIONS[0].1 - bar - 1e-6 && *t < SONG_END),
        "a count outside the song"
    );
}

#[test]
fn a_section_repeated_under_one_name_is_neither_counted_nor_announced_again() {
    let song = Song {
        sections: vec![
            Section::named(0.0, 8.0, "Chorus 3"),
            Section::named(8.0, 16.0, "Chorus 3"),
            Section::named(16.0, 24.0, "Verse"),
        ],
        start: 0.0,
        end: 24.0,
        count_in: None,
    };
    let notes = notes(
        &song,
        &TempoMap::default(),
        &Options {
            count_out: false,
            ..Options::default()
        },
    );
    let cues: Vec<f64> = on(&notes, Role::Guide).iter().map(|(t, _, _)| *t).collect();
    assert_eq!(cues, [0.0, 14.0], "the chorus once (from 0), the verse a bar before it");
    assert!(
        on(&notes, Role::Count).iter().all(|(t, _, _)| *t >= 14.0),
        "counted into the verse only"
    );
}

#[test]
fn the_song_is_counted_out_over_its_last_two_bars_and_ended() {
    // Waltz: 100 bpm in 3/4 (a bar is 1.8 s), Verse 0-3.6, Chorus 3.6-7.2.
    let song = Song {
        sections: vec![Section::named(0.0, 3.6, "Verse"), Section::named(3.6, 7.2, "Chorus")],
        start: 0.0,
        end: 7.2,
        count_in: None,
    };
    let notes = notes(&song, &TempoMap::constant(100.0, TimeSignature::new(3, 4)), &Options::default());
    let counts: Vec<(f64, u8)> = on(&notes, Role::Count)
        .iter()
        .map(|(t, p, _)| ((t * 1000.0).round() / 1000.0, count::number(*p).unwrap()))
        .collect();
    // Into the chorus: 1 2 3 from 1.8 s. Out: 1 _ 2 | 1 2 3 from 3.6 s
    // (beats 1 and 3 of the first bar, every beat of the second).
    assert_eq!(
        counts,
        [(1.8, 1), (2.4, 2), (3.0, 3), (3.6, 1), (4.8, 2), (5.4, 1), (6.0, 2), (6.6, 3)]
    );
    let cues: Vec<(f64, u8)> = on(&notes, Role::Guide)
        .iter()
        .map(|(t, p, _)| ((t * 1000.0).round() / 1000.0, *p))
        .collect();
    assert_eq!(
        cues,
        [(0.0, Cue::Verse.note()), (1.8, Cue::Chorus.note()), (3.6, Cue::Ending.note())]
    );
}

#[test]
fn a_count_in_marker_counts_only_its_last_bar_and_announces_from_it() {
    let song = Song {
        sections: vec![Section::named(4.0, 12.0, "Verse 1")],
        start: 0.0,
        end: 12.0,
        count_in: Some(0.0),
    };
    let notes = notes(
        &song,
        &TempoMap::default(),
        &Options {
            count_out: false,
            ..Options::default()
        },
    );
    let counts: Vec<f64> = on(&notes, Role::Count).iter().map(|(t, _, _)| *t).collect();
    assert_eq!(counts, [2.0, 2.5, 3.0, 3.5], "two bars from the marker, the last counted");
    assert_eq!(on(&notes, Role::Guide)[0].0, 2.0, "announced a bar before, after the marker");
}

#[test]
fn six_eight_clicks_every_eighth_and_accents_the_bar() {
    let segment = segments(&TempoMap::constant(120.0, TimeSignature::new(6, 8)), 0.0, 3.0);
    let clicks = click_notes(&segment, 3.0, Every::Auto);
    // An eighth at 120 is 0.25 s: twelve in 3 s, accented every six.
    assert_eq!(clicks.len(), 12);
    let accents: Vec<f64> = clicks.iter().filter(|n| n.pitch == click::ACCENT).map(|n| n.at).collect();
    assert_eq!(accents, [0.0, 1.5]);
}

#[test]
fn a_song_that_ends_in_a_thousand_years_clicks_as_far_as_the_most() {
    let end = 3e10;
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let clicks = click_notes(&segments(&tempo, 0.0, end), end, Every::Auto);
    assert_eq!(clicks.len(), MOST_CLICKS);
}

#[test]
fn a_slow_song_clicks_eighths_and_a_meter_change_starts_the_bar_again() {
    let mut change = TempoPoint::new(4.0, 120.0);
    change.signature = Some(TimeSignature::new(3, 4));
    let tempo = TempoMap::from_points(60.0, TimeSignature::COMMON, [TempoPoint::new(0.0, 60.0), change]);
    let clicks = click_through(&tempo, 0.0, 7.0, Every::Auto);
    let before: Vec<u8> = clicks.iter().filter(|n| n.at < 4.0).map(|n| n.pitch).collect();
    assert_eq!(before, [60, 62, 61, 62, 61, 62, 61, 62], "60 bpm: beats and eighths");
    let after: Vec<(f64, u8)> = clicks.iter().filter(|n| n.at >= 4.0).map(|n| (n.at, n.pitch)).collect();
    assert_eq!(
        after,
        [(4.0, 60), (4.5, 61), (5.0, 61), (5.5, 60), (6.0, 61), (6.5, 61)],
        "120 in 3/4 from 4 s, its bar from there"
    );
}

/// 60 bpm for two bars (8 s), then 120: the count into the section after the
/// change is spoken at 120, on its clicks, and the click counts its bars on.
#[test]
fn a_section_after_a_tempo_change_is_counted_at_its_own_tempo() {
    let tempo = TempoMap::from_points(
        60.0,
        TimeSignature::COMMON,
        [TempoPoint::new(0.0, 60.0), TempoPoint::new(9.0, 120.0)],
    );
    let song = Song {
        // The change a beat into the third bar; the chorus two bars later.
        sections: vec![Section::named(0.0, 12.5, "Verse"), Section::named(12.5, 16.5, "Chorus")],
        start: 0.0,
        end: 16.5,
        count_in: None,
    };
    let options = Options {
        count_out: false,
        every: Every::Beat,
        ..Options::default()
    };
    let notes = notes(&song, &tempo, &options);
    let near = |heard: Vec<f64>, wanted: &[f64]| {
        assert_eq!(heard.len(), wanted.len(), "{heard:?}");
        assert!(
            heard.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-6),
            "{heard:?}, not {wanted:?}"
        );
    };
    near(
        on(&notes, Role::Count).iter().map(|(at, _, _)| *at).collect(),
        &[10.5, 11.0, 11.5, 12.0],
    );
    near(on(&notes, Role::Guide).iter().map(|(at, _, _)| *at).collect(), &[0.0, 10.5]);
    let accents = on(&notes, Role::Click).into_iter().filter(|(_, pitch, _)| *pitch == click::ACCENT);
    near(accents.map(|(at, _, _)| at).collect(), &[0.0, 4.0, 8.0, 10.5, 12.5, 14.5]);
}

/// Slowing from 120 to 60 over four seconds: every beat clicked where the
/// tempo map has it.
#[test]
fn a_ramp_is_clicked_on_the_song_s_own_beats() {
    let mut ramp = TempoPoint::new(0.0, 120.0);
    ramp.shape = tempo_map::TempoShape::Linear;
    let tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [ramp, TempoPoint::new(4.0, 60.0)]);
    let clicks = click_through(&tempo, 0.0, 6.0, Every::Beat);
    for (beat, click) in clicks.iter().enumerate() {
        assert!((tempo.beats_at(time::Seconds(click.at)).0 - beat as f64).abs() < 1e-6, "{click:?}");
    }
    assert_eq!(clicks.len(), 8, "six beats in the ramp, two after");
}

/// A ramp from the song's start to its very end, and a song after another
/// at its own tempo: the first is clicked down the ramp, the second counted
/// and clicked as it would be alone.
#[test]
fn a_ramp_to_the_end_is_followed_and_a_tempo_before_the_song_is_not() {
    let song = |start: f64, end: f64| Song {
        sections: vec![Section::named(start, end, "Verse")],
        start,
        end,
        count_in: None,
    };
    let mut ramp = TempoPoint::new(0.0, 120.0);
    ramp.shape = tempo_map::TempoShape::Linear;
    let tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [ramp, TempoPoint::new(8.0, 60.0)]);
    let clicks = on(&notes(&song(0.0, 8.0), &tempo, &Options::default()), Role::Click);
    assert!(
        (tempo.beats_at(time::Seconds(clicks[4].0)).0 - 4.0).abs() < 1e-6 && clicks[4].0 > 2.05,
        "{clicks:?}"
    );

    let tempo = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [TempoPoint::new(0.0, 120.0), TempoPoint::new(8.0, 80.0)],
    );
    let alone = TempoMap::constant(80.0, TimeSignature::COMMON);
    let heard = notes(&song(8.0, 20.0), &tempo, &Options::default());
    assert_eq!(heard, notes(&song(8.0, 20.0), &alone, &Options::default()));
}

fn kind() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "Intro",
        "Verse",
        "Verse 2",
        "Chorus",
        "Chorus",
        "Bridge",
        "Pre-Chorus",
        "Outro",
        "Groove",
        "Tag",
    ])
}

prop_compose! {
    /// A song of 1 to 8 sections, each 1 to 8 bars, at 60 to 180 bpm, in a
    /// meter of 2 to 7 over 4 or 8.
    fn a_song()(bpm in 60.0..180.0f64, num in 2u32..8, den in prop::sample::select(vec![4u32, 8]), bars in prop::collection::vec((1u32..9, kind()), 1..9))
        -> (Song, TempoMap) {
        let tempo = TempoMap::constant(bpm, TimeSignature::new(num, den));
        let bar = 60.0 / bpm * 4.0 / f64::from(den) * f64::from(num);
        let mut at = 0.0;
        let sections = bars.iter().map(|(n, name)| {
            let start = at;
            at += f64::from(*n) * bar;
            Section::named(start, at, name)
        }).collect();
        (Song { sections, start: 0.0, end: at, count_in: None }, tempo)
    }
}

proptest! {
    #[test]
    fn every_beat_has_exactly_one_click((song, tempo) in a_song()) {
        let options = Options { every: Every::Beat, ..Options::default() };
        let clicks: Vec<GuideNote> = notes(&song, &tempo, &options).into_iter().filter(|n| n.role == Role::Click).collect();
        let signature = tempo.signature_at(time::Seconds(0.0));
        let beat = 60.0 / tempo.tempo_at(time::Seconds(0.0)) * 4.0 / f64::from(signature.denominator);
        let beats = (song.end / beat - 1e-6).ceil() as usize;
        prop_assert_eq!(clicks.len(), beats);
        for (k, click) in clicks.iter().enumerate() {
            prop_assert!((click.at - k as f64 * beat).abs() < 1e-9);
            let downbeat = k % signature.numerator as usize == 0;
            prop_assert_eq!(click.pitch == click::ACCENT, downbeat);
        }
    }

    #[test]
    fn no_note_on_a_track_runs_into_the_next((song, tempo) in a_song()) {
        for written in items(&song, &tempo, &Options::default()) {
            let mut list: Vec<_> = written.content.notes.values().collect();
            list.sort_by_key(|n| n.start);
            for pair in list.windows(2) {
                prop_assert!(pair[0].end() <= pair[1].start || pair[0].start == pair[1].start, "{:?}: {:?} runs into {:?}", written.role, pair[0], pair[1]);
                prop_assert!(pair[0].length >= 1);
            }
            // Never the same note twice at one tick (two different words
            // at one moment are old Studio's: two sections a bar apart
            // from the song's start are both announced at 0).
            for (k, a) in list.iter().enumerate() {
                prop_assert!(!list[k + 1..].iter().any(|b| b.start == a.start && b.pitch == a.pitch), "{:?}: {:?} twice", written.role, a);
            }
        }
    }

    #[test]
    fn the_same_song_gives_the_same_guide((song, tempo) in a_song()) {
        prop_assert_eq!(items(&song, &tempo, &Options::default()), items(&song, &tempo, &Options::default()));
    }
}

#[test]
fn a_click_says_how_finely_it_goes_and_is_written_so_again() {
    let tempo = TempoMap::default();
    let beats = crate::click_over(2.0, 6.0, &tempo, Every::Auto).expect("room for one");
    let sixteenths = crate::click_over(2.0, 6.0, &tempo, Every::Sixteenth).expect("room for one");
    assert_eq!(sixteenths.content.notes.len(), 4 * beats.content.notes.len());
    let item = sixteenths.item(item::ItemId(1), track::TrackId(1));
    assert_eq!((item.position, item.length), (2.0, 4.0));
    assert_eq!(crate::every_of(&item.data), Every::Sixteenth);
    assert_eq!(midi_item::MidiItem::of(&item), Some(sixteenths.content));
    assert_eq!(crate::every_of(&beats.item(item::ItemId(2), track::TrackId(1)).data), Every::Auto);
    assert!(crate::click_over(6.0, 6.0, &tempo, Every::Beat).is_none());
}
