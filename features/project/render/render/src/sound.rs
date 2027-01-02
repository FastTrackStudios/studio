//! Two sounds against each other (`listen.compare_sounds`): the song, an
//! export of it, or any sound file, lined up in time and at the same
//! loudness. What differs is said in words first ([`findings`]), figures
//! after. Made for judging by: nothing here makes one sound like the other.

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ListenError, Loudness, SILENCE, Span};

/// The longest file a comparison reads, seconds.
pub const MAX_SOUND_S: f64 = 1_800.0;
/// Alike at least this much (-1 to 1, where they line up) is one recording.
pub const SAME_RECORDING: f64 = 0.5;
/// A change in tone, level or the hits is worth saying from this, dB.
pub const SAID_FROM_DB: f64 = 1.0;
/// A change in width is worth saying from this (side over mid).
pub const WIDTH_SAID_FROM: f64 = 0.1;
/// An export's hits this much flatter have moved far from the mix, dB.
pub const FAR_PUNCH_DB: f64 = 3.0;
/// A range of an export's tone moved this much is far from the mix, dB.
pub const FAR_TONE_DB: f64 = 2.0;
/// Fewer hits than this in a stretch say nothing about its punch.
pub const ENOUGH_HITS: u32 = 3;

/// One of the two: the song as it is now through its master (`"song"`), or
/// a sound file (`{"file": {"path": "Renders/Song.wav"}}`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    /// The song's master, rendered offline over `span`.
    #[default]
    Song,
    /// A mono or stereo file, up to 30 minutes: WAV, AIFF, FLAC, MP3, AAC
    /// or Ogg.
    File {
        /// From the song's folder, or a whole path.
        path: String,
        /// Where in the song the file begins, seconds: what places the
        /// song's sections when neither sound is the song.
        #[serde(default)]
        from: f64,
    },
}

/// Compare `b` with `a`, both at the same loudness: every change in the
/// answer is from `a` to `b`. An export against its mix is `b` the file,
/// `a` left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareSounds {
    /// What `b` is held against; the song unless given.
    #[serde(default)]
    pub a: Sound,
    pub b: Sound,
    /// Only this stretch of the song, seconds; none: all of it.
    #[serde(default)]
    pub span: Option<Span>,
    /// Each of the song's sections (its regions) too. Only for one
    /// recording: another song has none to match.
    #[serde(default = "yes")]
    pub sections: bool,
    /// Only what matters ([`SoundsShort`]): the findings and warnings, and
    /// each stretch's loudness, true peak and punch.
    #[serde(default)]
    pub short: bool,
}

fn yes() -> bool {
    true
}

impl CompareSounds {
    /// # Errors
    ///
    /// The song twice, a file with no path, or no stretch.
    pub fn check(&self) -> Result<(), ListenError> {
        if self.a == Sound::Song && self.b == Sound::Song {
            return Err(ListenError::SameSound);
        }
        for sound in [&self.a, &self.b] {
            if let Sound::File { path, from } = sound {
                if path.trim().is_empty() {
                    return Err(ListenError::NoFile);
                }
                if !from.is_finite() {
                    return Err(ListenError::NotATime { at: *from });
                }
            }
        }
        self.span.map_or(Ok(()), |span| span.check())
    }
}

/// Where `b` lies against `a`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LinedUp {
    /// How much later in `b` the same moment comes than in `a`, seconds.
    pub b_later_s: f64,
    /// How alike the two waveforms are there, 0 to 1.
    pub alike: f64,
    /// `b` is upside down against `a`.
    pub inverted: bool,
}

/// One sound over one stretch, as it is: nothing matched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundFigures {
    pub loudness: Loudness,
    /// dB in each third of an octave, the mean of both sides' powers.
    pub thirds_db: Vec<f64>,
    /// Side over mid.
    pub width: f64,
    /// Left against right, -1 to 1.
    pub correlation: f64,
    /// Its loudness folded to mono against stereo, LU: 0 loses nothing,
    /// -3 is two unrelated sides.
    pub mono_db: f64,
    /// Hits found in the stretch.
    pub hits: u32,
    /// How far the middle hit's peak (35 ms) stands above the level around
    /// it (the median over 400 ms each way), dB, at most 40.
    pub punch_db: Option<f64>,
}

/// One named range of the spectrum.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RangeChange {
    pub name: String,
    pub from_hz: f64,
    pub to_hz: f64,
    /// At the same loudness, dB.
    pub db: f64,
}

/// From `a` to `b` over one stretch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StretchCompared {
    /// The section's name; none: all that was compared.
    #[serde(default)]
    pub section: Option<String>,
    /// Where it is in the song (in `a`, when it isn't of the song).
    pub span: Span,
    pub a: SoundFigures,
    pub b: SoundFigures,
    /// How much louder it is in `b` with the whole matched: a section
    /// pushed forward or held back. 0 for the whole.
    pub level_db: f64,
    /// Each third at the stretch's own loudness, dB; none where neither
    /// has anything to hear.
    pub thirds_db: Vec<Option<f64>>,
    /// The same in named ranges.
    pub ranges: Vec<RangeChange>,
    /// The change in `punch_db`, dB: negative, flatter. The same hits in
    /// both when it's one recording, else each one's own.
    pub punch_db: Option<f64>,
}

/// `listen.compare_sounds`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundsCompared {
    /// What's clearly different, in words, all of it first.
    pub findings: Vec<String>,
    /// An export far from its mix in punch or tone; empty for two songs.
    pub warnings: Vec<String>,
    /// One recording, lined up. Otherwise two songs: overall tone and punch.
    pub same_recording: bool,
    pub lined_up: LinedUp,
    /// What `b` was brought by to `a`'s loudness, dB.
    pub matched_db: f64,
    pub thirds_hz: Vec<f64>,
    pub whole: StretchCompared,
    pub sections: Vec<StretchCompared>,
    /// What to know of the figures: what wasn't compared, and why.
    pub notes: Vec<String>,
    pub ms: f64,
}

/// One sound over one stretch, in short.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundShort {
    pub integrated_lufs: f64,
    pub true_peak_dbtp: f64,
    pub punch_db: Option<f64>,
}

/// [`StretchCompared`], in short.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StretchShort {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub span: Span,
    pub a: SoundShort,
    pub b: SoundShort,
    pub level_db: f64,
    /// As [`StretchCompared::punch_db`]: of the same hits.
    pub punch_db: Option<f64>,
}

/// [`SoundsCompared`] without what fills a page: no spectra, no ranges. To
/// the hundredth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundsShort {
    pub findings: Vec<String>,
    pub warnings: Vec<String>,
    pub same_recording: bool,
    pub matched_db: f64,
    pub whole: StretchShort,
    pub sections: Vec<StretchShort>,
    pub notes: Vec<String>,
}

/// `value` to the hundredth.
fn hundredth(value: f64) -> f64 {
    let half = if value < 0.0 { -0.5 } else { 0.5 };
    (value * 100.0 + half) as i64 as f64 / 100.0
}

impl StretchCompared {
    fn short(&self) -> StretchShort {
        let sound = |figures: &SoundFigures| SoundShort {
            integrated_lufs: hundredth(figures.loudness.integrated_lufs),
            true_peak_dbtp: hundredth(figures.loudness.true_peak_dbtp),
            punch_db: figures.punch_db.map(hundredth),
        };
        StretchShort {
            section: self.section.clone(),
            span: Span::new(hundredth(self.span.from), hundredth(self.span.to)),
            a: sound(&self.a),
            b: sound(&self.b),
            level_db: hundredth(self.level_db),
            punch_db: self.punch_db.map(hundredth),
        }
    }
}

impl SoundsCompared {
    /// What to read first of it, and for most questions all of it.
    #[must_use]
    pub fn short(&self) -> SoundsShort {
        SoundsShort {
            findings: self.findings.clone(),
            warnings: self.warnings.clone(),
            same_recording: self.same_recording,
            matched_db: hundredth(self.matched_db),
            whole: self.whole.short(),
            sections: self.sections.iter().map(StretchCompared::short).collect(),
            notes: self.notes.clone(),
        }
    }
}

/// `1.5 dB up`, `1.5 dB down`.
fn moved(db: f64, up: &str, down: &str) -> String {
    format!("{:.1} dB {}", db.abs(), if db > 0.0 { up } else { down })
}

/// A stretch's clear differences, most of each kind first.
fn differences(stretch: &StretchCompared) -> Vec<String> {
    let mut said = Vec::new();
    if let Some(db) = stretch.clear_punch().filter(|db| db.abs() >= SAID_FROM_DB) {
        said.push(format!("hits {}", moved(db, "punchier", "flatter")));
    }
    let mut ranges: Vec<&RangeChange> = stretch.ranges.iter().filter(|range| range.db.abs() >= SAID_FROM_DB).collect();
    ranges.sort_by(|x, y| y.db.abs().total_cmp(&x.db.abs()));
    said.extend(
        ranges
            .iter()
            .map(|range| format!("{} {}", range.name, moved(range.db, "up", "down"))),
    );
    if stretch.level_db.abs() >= SAID_FROM_DB {
        said.push(format!("{} against the rest", moved(stretch.level_db, "louder", "quieter")));
    }
    let (a, b) = (&stretch.a, &stretch.b);
    if (b.width - a.width).abs() >= WIDTH_SAID_FROM {
        let word = if b.width > a.width { "wider" } else { "narrower" };
        said.push(format!("{word} (side over mid {:.2}, was {:.2})", b.width, a.width));
    }
    let mono = b.mono_db - a.mono_db;
    if mono.abs() >= SAID_FROM_DB {
        said.push(format!("loses {} in mono", moved(mono, "less", "more")));
    }
    said
}

impl StretchCompared {
    fn name(&self) -> &str {
        self.section.as_deref().unwrap_or("Overall")
    }

    /// The change in punch, when enough hits say it.
    fn clear_punch(&self) -> Option<f64> {
        self.punch_db.filter(|_| self.a.hits.min(self.b.hits) >= ENOUGH_HITS)
    }

    /// Silent in one of the two alone.
    fn missing(&self) -> Option<&'static str> {
        let quiet = |figures: &SoundFigures| figures.loudness.integrated_lufs <= SILENCE;
        match (quiet(&self.a), quiet(&self.b)) {
            (true, false) => Some("a"),
            (false, true) => Some("b"),
            (true, true) | (false, false) => None,
        }
    }
}

/// What's clearly different in words: the loudness matched away first, then
/// the whole, then each section that differs, in the song's order.
#[must_use]
pub fn findings(whole: &StretchCompared, sections: &[StretchCompared]) -> Vec<String> {
    let (a, b) = (whole.a.loudness.integrated_lufs, whole.b.loudness.integrated_lufs);
    let mut said = Vec::new();
    if let Some(silent) = whole.missing() {
        said.push(format!("{silent} is silent: nothing to compare"));
        return said;
    }
    if (b - a).abs() >= 0.1 {
        let louder = moved(b - a, "louder", "quieter");
        said.push(format!("b is {louder} ({b:.1} against {a:.1} LUFS); matched for everything below"));
    }
    let before = said.len();
    for stretch in core::iter::once(whole).chain(sections) {
        if let Some(silent) = stretch.missing() {
            said.push(format!("{}: silent in {silent} alone", stretch.name()));
            continue;
        }
        let differs = differences(stretch);
        if !differs.is_empty() {
            said.push(format!("{}: {}", stretch.name(), differs.join(", ")));
        }
    }
    if said.len() == before {
        said.push("no clear difference in tone, punch, width or the sections' levels at the same loudness".into());
    }
    said
}

/// Where an export's punch or tone moved far from what it's an export of.
#[must_use]
pub fn warnings(whole: &StretchCompared, sections: &[StretchCompared]) -> Vec<String> {
    core::iter::once(whole)
        .chain(sections)
        .filter(|stretch| stretch.missing().is_none())
        .filter_map(|stretch| {
            let mut far = Vec::new();
            if let Some(db) = stretch.clear_punch().filter(|db| db.abs() >= FAR_PUNCH_DB) {
                far.push(format!("hits {}", moved(db, "punchier", "flatter")));
            }
            let ranges = stretch.ranges.iter().filter(|range| range.db.abs() >= FAR_TONE_DB);
            far.extend(ranges.map(|range| format!("{} {}", range.name, moved(range.db, "up", "down"))));
            (!far.is_empty()).then(|| format!("{} is far from a: {}", stretch.name(), far.join(", ")))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::{Bands, Figures};

    fn figures(lufs: f64) -> SoundFigures {
        let mut loudness = Figures::silent(Bands::Third).loudness;
        loudness.integrated_lufs = lufs;
        SoundFigures {
            loudness,
            thirds_db: Vec::new(),
            width: 0.4,
            correlation: 0.8,
            mono_db: -0.5,
            hits: 12,
            punch_db: Some(14.0),
        }
    }

    fn stretch(section: Option<&str>) -> StretchCompared {
        StretchCompared {
            section: section.map(Into::into),
            span: Span::new(0.0, 10.0),
            a: figures(-14.0),
            b: figures(-14.0),
            level_db: 0.0,
            thirds_db: Vec::new(),
            ranges: ["lows", "mids"]
                .into_iter()
                .map(|name| RangeChange {
                    name: name.into(),
                    from_hz: 1.0,
                    to_hz: 2.0,
                    db: 0.0,
                })
                .collect(),
            punch_db: Some(0.0),
        }
    }

    #[test]
    fn nothing_moved_says_so_and_warns_of_nothing() {
        let whole = stretch(None);
        assert_eq!(findings(&whole, &[stretch(Some("Verse"))]).len(), 1);
        assert!(findings(&whole, &[])[0].starts_with("no clear difference"));
        assert!(warnings(&whole, &[]).is_empty());
    }

    #[test]
    fn a_flattened_chorus_is_said_in_words_and_warned_of() {
        let mut whole = stretch(None);
        whole.b.loudness.integrated_lufs = -8.0;
        let mut chorus = stretch(Some("Chorus"));
        chorus.punch_db = Some(-4.5);
        chorus.ranges[0].db = -1.2;
        chorus.ranges[1].db = 2.1;
        chorus.level_db = -1.5;
        chorus.b.width = 0.2;
        let sections = [stretch(Some("Verse")), chorus];
        assert_eq!(
            findings(&whole, &sections),
            [
                "b is 6.0 dB louder (-8.0 against -14.0 LUFS); matched for everything below",
                "Chorus: hits 4.5 dB flatter, mids 2.1 dB up, lows 1.2 dB down, 1.5 dB quieter against the rest, narrower (side over mid 0.20, was 0.40)",
            ]
        );
        assert_eq!(
            warnings(&whole, &sections),
            ["Chorus is far from a: hits 4.5 dB flatter, mids 2.1 dB up"]
        );
    }

    #[test]
    fn a_hit_or_two_says_nothing_of_the_punch() {
        let mut whole = stretch(None);
        whole.punch_db = Some(-9.0);
        whole.b.hits = 2;
        assert!(findings(&whole, &[])[0].starts_with("no clear"));
        assert!(warnings(&whole, &[]).is_empty());
    }

    #[test]
    fn a_section_silent_in_the_export_is_said_as_that() {
        let whole = stretch(None);
        let mut outro = stretch(Some("Outro"));
        outro.b = figures(SILENCE);
        outro.level_db = -186.0;
        assert_eq!(findings(&whole, &[outro.clone()]), ["Outro: silent in b alone"]);
        assert!(warnings(&whole, &[outro]).is_empty());
    }

    #[test]
    fn the_song_against_itself_a_file_with_no_name_and_an_empty_stretch_are_refused() {
        let file = |path: &str| Sound::File {
            path: path.into(),
            from: 0.0,
        };
        let asked = |a, b| CompareSounds {
            a,
            b,
            span: None,
            sections: true,
            short: false,
        };
        assert_eq!(asked(Sound::Song, Sound::Song).check(), Err(ListenError::SameSound));
        assert_eq!(asked(Sound::Song, file(" ")).check(), Err(ListenError::NoFile));
        assert_eq!(asked(file("a.wav"), file("b.wav")).check(), Ok(()));
        let mut empty = asked(Sound::Song, file("b.wav"));
        empty.span = Some(Span::new(2.0, 2.0));
        assert!(matches!(empty.check(), Err(ListenError::EmptySpan { .. })));
    }

    #[test]
    fn in_short_it_keeps_the_words_and_each_stretchs_loudness_and_punch() {
        let mut chorus = stretch(Some("Chorus"));
        chorus.punch_db = Some(-4.508);
        chorus.b.loudness.integrated_lufs = -14.337;
        chorus.a.thirds_db = vec![-30.0; 31];
        let whole = stretch(None);
        let sections = vec![stretch(Some("Verse")), chorus];
        let all = SoundsCompared {
            findings: findings(&whole, &sections),
            warnings: warnings(&whole, &sections),
            same_recording: true,
            lined_up: LinedUp {
                b_later_s: 0.0,
                alike: 1.0,
                inverted: false,
            },
            matched_db: 0.0,
            thirds_hz: Bands::Third.centres(),
            whole,
            sections,
            notes: vec!["something is soloed".into()],
            ms: 12.0,
        };
        let short = all.short();
        assert_eq!(
            (&short.findings, &short.warnings, &short.notes),
            (&all.findings, &all.warnings, &all.notes)
        );
        assert_eq!(short.warnings.len(), 1);
        let chorus = &short.sections[1];
        assert_eq!((chorus.section.as_deref(), chorus.punch_db), (Some("Chorus"), Some(-4.51)));
        assert_eq!((chorus.a.integrated_lufs, chorus.b.integrated_lufs), (-14.0, -14.34));
        let said = serde_json::to_string(&short).unwrap();
        assert!(said.len() < 1_200 && !said.contains("thirds"), "{}: {said}", said.len());
    }

    #[test]
    fn the_song_is_what_a_file_is_held_against_unless_told() {
        let asked: CompareSounds = serde_json::from_value(serde_json::json!({"b": {"file": {"path": "Renders/Song.wav"}}})).unwrap();
        assert_eq!((asked.a, asked.sections), (Sound::Song, true));
        assert_eq!(vec![asked.b].len(), 1);
    }
}
