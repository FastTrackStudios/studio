//! Patch changes as a followed show plays them: positions in the song's
//! own seconds (the show link's, `session_start` plus the time played, as
//! Ignition's arrangement places them), so a set that skips a song's
//! count-in starts it past bar 1 and every section still fires its own.

use signal_cues::{AutoPatches, Change, Cue, change_point};
use song_base::{Section, SongBase};
use tempo_map::{TempoMap, TimeSignature};

use super::{spans_of, spot_at};

fn section(name: &str, start: f64, end: f64) -> Section {
    Section { name: name.into(), colour: None, start, end }
}

fn cue(section: &str, patch: &str) -> Cue {
    Cue { section: section.into(), patch: patch.into(), alternate: None }
}

/// The show played from `from` seconds to `to`, a tick every 50 ms: the
/// patches fired, with the second each fired at.
fn played(base: &SongBase, cues: &[Cue], from: f64, to: f64) -> Vec<(f64, String)> {
    let mut auto = AutoPatches::default();
    let mut fired = Vec::new();
    let mut seconds = from;
    while seconds < to {
        let now_ms = (seconds - from) * 1e3;
        if let Some(point) = change_point(cues, &spot_at(base, seconds))
            && let Change::Fire(patch) = auto.at(3, &point, seconds, true, now_ms)
        {
            fired.push(((seconds * 100.0).round() / 100.0, patch));
        }
        seconds += 0.05;
    }
    fired
}

/// A song at 120 bpm (2 s a bar) with a two-bar count-in: Intro at bar 3.
fn counted_in() -> SongBase {
    SongBase {
        start: 0.0,
        end: 40.0,
        sections: vec![section("Intro", 4.0, 12.0), section("Verse", 12.0, 20.0), section("Tag", 20.0, 22.0), section("Chorus", 22.0, 30.0), section("Tag", 30.0, 32.0), section("Outro", 32.0, 40.0)],
        tempo: TempoMap::constant(120.0, TimeSignature::default()),
        reference: Vec::new(),
    }
}

#[test]
fn a_set_that_skips_the_count_in_fires_each_section_on_its_own_bar() {
    let cues = [cue("Intro", "Crunch 8th"), cue("Verse", "Crunch 8th"), cue("Tag", "Rhythm"), cue("Chorus", "Big Lead"), cue("Tag (2)", "Crunch 8th"), cue("Outro", "Big Lead")];
    // The set starts the song at bar 3 (its count-in skipped): 4 s in.
    let fired = played(&counted_in(), &cues, 4.0, 40.0);
    let at: Vec<(f64, &str)> = fired.iter().map(|(at, patch)| (*at, patch.as_str())).collect();
    assert_eq!(at, [(4.0, "Crunch 8th"), (12.0, "Crunch 8th"), (20.0, "Rhythm"), (22.0, "Big Lead"), (30.0, "Crunch 8th"), (32.0, "Big Lead")]);
    // Started anywhere in the count-in, the Intro's patch is ready at once.
    assert_eq!(played(&counted_in(), &cues, 1.0, 5.0)[0], (1.0, "Crunch 8th".to_owned()));
}

#[test]
fn bars_are_the_songs_own() {
    let spans = spans_of(&counted_in());
    let bars: Vec<(String, u32, i32, u32)> = spans.iter().map(|span| (span.name.clone(), span.nth, span.bar, span.bars)).collect();
    assert_eq!(bars[0], ("Intro".to_owned(), 1, 3, 4), "the Intro is the song's bar 3, count-in or none");
    assert_eq!(bars[4], ("Tag".to_owned(), 2, 16, 1));
}

/// The real Drive To LA, when `RECITAL_SONGS` names a copy of the
/// recital's song folders: each section's patch fires at its own start,
/// played from the arrangement's `session_start` (and from past its first
/// bars, as a set skipping a count-in would).
#[test]
fn drive_to_la_fires_its_sections_from_wherever_the_set_starts_it() {
    let Some(songs) = std::env::var_os("RECITAL_SONGS") else { return };
    let file = std::path::Path::new(&songs).join("Drive To LA").join("Drive To LA.session");
    let text = std::fs::read_to_string(&file).expect("Drive To LA's session");
    let base = song_base_project::base_of(&session_text::from_text(&text).expect("it parses"));
    let cues: Vec<Cue> = [
        ("Intro", "Crunch 8th"), ("Verse 1", "Crunch 8th"), ("PreChorus", "Crunch 8th"), ("DownChorus", "Crunch 8th"), ("Chorus", "Crunch 8th"),
        ("Interlude", "Big Lead"), ("Break", "Crunch 8th"), ("Verse 2", "Crunch 8th"), ("PreChorus 2", "Crunch 8th"), ("Chorus 2", "Crunch 8th"),
        ("Tag", "Crunch 8th"), ("Interlude (2)", "Big Lead"), ("Bridge", "Rhythm"), ("KEYS ONLY", "Rhythm"), ("Chorus 3", "Crunch 8th"),
        ("Tag (2)", "Crunch 8th"), ("Outro", "Big Lead"),
    ]
    .iter()
    .map(|(section, patch)| cue(section, patch))
    .collect();
    for start in [0.0, 3.0] {
        let fired = played(&base, &cues, start, base.end);
        let starts: Vec<f64> = base.sections.iter().filter(|each| each.name != "END").map(|each| each.start.max(start)).collect();
        let at: Vec<f64> = fired.iter().map(|(at, _)| *at).collect();
        assert_eq!(at.len(), starts.len(), "one change a section, from {start}: {fired:?}");
        for (fired, section) in at.iter().zip(&starts) {
            assert!((fired - section).abs() <= 0.051, "fired at {fired}, the section starts at {section}");
        }
        eprintln!("from {start} s: {fired:?}");
    }
}
